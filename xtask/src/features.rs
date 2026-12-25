//! The feature check (ADR 0016, decision 2): a module under
//! `server/src/features` uses another only through that one's `api`, the uses
//! do not go round in a circle, and those outside the [`FOUNDATION`] only become
//! fewer, its own among them too.
//!
//! The files are read as tokens: a comment or a string is no use, and a path is
//! one wherever it stands, in a macro too. What is under `#[cfg(test)]` is left
//! out, with the files of such a module.

use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};

use proc_macro2::{Delimiter, TokenStream, TokenTree};

/// What every feature may use. ADR 0016 names these, and only a decision there
/// changes them.
const FOUNDATION: [&str; 5] = ["combat", "inventory", "movement", "progress", "travel"];

/// How many uses there are outside the [`FOUNDATION`]. Who needs a new one takes
/// a hook of the registrar or a type of the core instead.
pub const OTHER_USES: usize = 4;

/// How many of the [`OTHER_USES`] are the foundation's own. All of these are to
/// go: what everyone uses should not need a feature that few use.
pub const ITS_OWN: usize = 2;

pub struct Report {
    pub problems: Vec<String>,
    features: usize,
    uses: usize,
    others: usize,
}

impl Report {
    pub fn summary(&self) -> String {
        let state = if self.problems.is_empty() {
            "OK"
        } else {
            "FAILED"
        };
        let (features, uses, others) = (self.features, self.uses, self.others);
        format!(
            "features: {state} ({features} features, {uses} uses between them, \
             {others} outside the foundation)"
        )
    }
}

/// What the files say, with the place where it is first said.
#[derive(Default)]
struct Found {
    features: BTreeSet<String>,
    uses: BTreeMap<(String, String), String>,
    problems: Vec<String>,
}

/// Checks the features that `features/mod.rs` names. `read` gives a file under
/// `server/src`, if there is one; `other_uses` is [`OTHER_USES`] and `its_own`
/// is [`ITS_OWN`].
pub fn check(
    read: impl Fn(&Path) -> Option<String>,
    other_uses: usize,
    its_own: usize,
) -> Result<Report, String> {
    let mut found = Found::default();
    let mut modules = vec![vec!["features".to_owned()]];
    while let Some(module) = modules.pop() {
        let base: PathBuf = module.iter().collect();
        let mut files = [base.with_extension("rs"), base.join("mod.rs")].into_iter();
        let file = files.find_map(|file| Some((read(&file)?, file)));
        let (text, file) = file.ok_or(format!("{}: no such module", base.display()))?;
        let tokens: TokenStream = text
            .parse()
            .map_err(|e| format!("{}: {e}", file.display()))?;
        let mut scan = Scan {
            file: &file,
            found: &mut found,
            modules: &mut modules,
        };
        scan.tokens(tokens, &module, &[]);
    }
    if found.features.is_empty() {
        return Err("features/mod.rs names no feature".to_owned());
    }
    let mut problems = std::mem::take(&mut found.problems);
    problems.extend(circles(&found.uses));
    let others = outside_the_foundation(&found.uses, |_| true);
    let own = outside_the_foundation(&found.uses, |from| FOUNDATION.contains(&from));
    for (uses, by, name, allowed) in [
        (&others, "", "OTHER_USES", other_uses),
        (&own, " by the foundation", "ITS_OWN", its_own),
    ] {
        let n = uses.len();
        match n.cmp(&allowed) {
            Ordering::Greater => problems.push(format!(
                "{n} uses outside the foundation{by}, {allowed} allowed: {}",
                uses.join(", ")
            )),
            Ordering::Less => problems.push(format!(
                "{n} uses outside the foundation{by}: lower {name} from {allowed} to that"
            )),
            Ordering::Equal => {}
        }
    }
    Ok(Report {
        problems,
        features: found.features.len(),
        uses: found.uses.len(),
        others: others.len(),
    })
}

struct Scan<'a> {
    file: &'a Path,
    found: &'a mut Found,
    /// The modules whose files are still to be read.
    modules: &'a mut Vec<Vec<String>>,
}

impl Scan<'_> {
    /// Takes the paths and the modules out of `tokens`, which stand in `module`.
    /// Every path in them starts with `prefix`: what stands in front of the
    /// braces in `use a::{b, c}`.
    fn tokens(&mut self, tokens: TokenStream, module: &[String], prefix: &[String]) {
        let tokens: Vec<TokenTree> = tokens.into_iter().collect();
        let mut path = prefix.to_vec();
        // Whether the path goes on with the next name.
        let mut open = !prefix.is_empty();
        let mut line = 0;
        let mut i = 0;
        while let Some(token) = tokens.get(i) {
            let next = &tokens[i + 1..];
            i += 1;
            match (token, next) {
                (TokenTree::Punct(p), _) if p.as_char() == '#' && is_test(next) => {
                    i += rest_of_item(next);
                }
                (TokenTree::Ident(word), [TokenTree::Ident(name), body, ..]) if word == "mod" => {
                    let inner = [module, &[name.to_string()]].concat();
                    if let TokenTree::Group(body) = body {
                        self.tokens(body.stream(), &inner, &[]);
                    } else {
                        if module.len() == 1 {
                            self.found.features.insert(name.to_string());
                        }
                        self.modules.push(inner);
                    }
                    i += 2;
                }
                (TokenTree::Ident(name), _) => {
                    if !open {
                        self.path(&path, module, line);
                        path.clear();
                    }
                    path.push(name.to_string());
                    open = false;
                    line = name.span().start().line;
                }
                (TokenTree::Punct(p), [TokenTree::Punct(q), ..])
                    if (p.as_char(), q.as_char()) == (':', ':') =>
                {
                    open = true;
                    i += 1;
                }
                (TokenTree::Group(group), _) if open && group.delimiter() == Delimiter::Brace => {
                    self.tokens(group.stream(), module, &path);
                    path.clear();
                    open = false;
                }
                _ => {
                    self.path(&path, module, line);
                    path.clear();
                    open = false;
                    match token {
                        TokenTree::Group(group) => self.tokens(group.stream(), module, &[]),
                        TokenTree::Punct(p) if p.as_char() == ',' => {
                            path = prefix.to_vec();
                            open = !prefix.is_empty();
                        }
                        _ => {}
                    }
                }
            }
        }
        if !open {
            self.path(&path, module, line);
        }
    }

    /// `path` stands in `module`, at `line`.
    fn path(&mut self, path: &[String], module: &[String], line: usize) {
        let mut full: Vec<&str> = match path.first().map(String::as_str) {
            Some("crate") => Vec::new(),
            Some("self" | "super") => module.iter().map(String::as_str).collect(),
            _ => return,
        };
        for name in path {
            match name.as_str() {
                "crate" | "self" => {}
                "super" => {
                    full.pop();
                }
                name => full.push(name),
            }
        }
        let ([_, from, ..], ["features", to, inside @ ..]) = (module, &full[..]) else {
            return;
        };
        if from == to || !self.found.features.contains(*to) {
            return;
        }
        let place = format!("{}:{line}", self.file.display());
        if inside.first() != Some(&"api") {
            let problem = format!("{place}: {from} uses {to}, but not its api");
            self.found.problems.push(problem);
        }
        let used = (from.clone(), (*to).to_owned());
        self.found.uses.entry(used).or_insert(place);
    }
}

/// Whether the brackets of an attribute come next that say `cfg(test)`.
fn is_test(next: &[TokenTree]) -> bool {
    let Some(TokenTree::Group(attribute)) = next.first() else {
        return false;
    };
    attribute.stream().to_string().replace(' ', "") == "cfg(test)"
}

/// How many of `tokens` belong to the item whose attribute they start with: up
/// to a `;`, or up to braces that are not part of a path.
fn rest_of_item(tokens: &[TokenTree]) -> usize {
    let mut in_path = false;
    let end = tokens.iter().position(|token| {
        let end = match token {
            TokenTree::Punct(p) => p.as_char() == ';',
            TokenTree::Group(group) => group.delimiter() == Delimiter::Brace && !in_path,
            _ => false,
        };
        in_path = matches!(token, TokenTree::Punct(p) if p.as_char() == ':');
        end
    });
    end.map_or(tokens.len(), |end| end + 1)
}

/// The uses outside the [`FOUNDATION`] of the features that are `whose`.
fn outside_the_foundation(
    uses: &BTreeMap<(String, String), String>,
    whose: impl Fn(&str) -> bool,
) -> Vec<String> {
    let others = uses
        .iter()
        .filter(|((from, to), _)| whose(from) && !FOUNDATION.contains(&&to[..]));
    let told = others.map(|((from, to), place)| format!("{from} -> {to} ({place})"));
    told.collect()
}

fn circles(uses: &BTreeMap<(String, String), String>) -> Vec<String> {
    let all: BTreeSet<(&str, &str)> = uses.keys().map(|(a, b)| (&a[..], &b[..])).collect();
    let mut circles = BTreeSet::new();
    for &(from, to) in &all {
        let Some(mut circle) = way(&all, to, from) else {
            continue;
        };
        // Each circle once, from the first of its names on.
        while circle.iter().any(|name| *name < circle[0]) {
            circle.rotate_left(1);
        }
        circles.insert(circle);
    }
    let told = circles.iter().map(|circle| {
        let next = circle.iter().cycle().skip(1);
        let steps = circle.iter().zip(next).map(|(from, to)| {
            let place = &uses[&(from.to_string(), to.to_string())];
            format!("{from} -> {to} ({place})")
        });
        format!("a circle: {}", steps.collect::<Vec<_>>().join(", "))
    });
    told.collect()
}

/// The shortest way along `uses`, with both its ends.
fn way<'a>(uses: &BTreeSet<(&'a str, &'a str)>, from: &'a str, to: &str) -> Option<Vec<&'a str>> {
    let mut seen = BTreeSet::from([from]);
    let mut ways = VecDeque::from([vec![from]]);
    while let Some(way) = ways.pop_front() {
        let at = way[way.len() - 1];
        if at == to {
            return Some(way);
        }
        for &(_, next) in uses.iter().filter(|(a, _)| *a == at) {
            if seen.insert(next) {
                ways.push_back([&way[..], &[next]].concat());
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The problems of a server with the features `bag` and `shop`, whose files
    /// say this, and an empty `combat`, if `other_uses` are allowed.
    fn problems(bag: &str, shop: &str, other_uses: usize) -> Vec<String> {
        let read = |path: &Path| match path.to_str()? {
            "features/mod.rs" => Some("mod bag; mod combat; mod shop;".to_owned()),
            "features/combat.rs" => Some(String::new()),
            "features/bag.rs" => Some(bag.to_owned()),
            "features/shop/mod.rs" => Some(shop.to_owned()),
            _ => None,
        };
        check(read, other_uses, 0).unwrap().problems
    }

    #[test]
    fn a_feature_is_used_through_its_api() {
        for through in [
            "use crate::features::bag::api as bag;",
            "use crate::{features::bag::api::{self, Item}, store::Store,};",
            "fn f() -> Vec<u8> { vec![super::bag::api::size()] }",
        ] {
            assert_eq!(problems("", through, 1), [""; 0], "{through}");
        }
        for past in [
            "use crate::features::bag::parts::Item;",
            "use crate::features::bag::{api, parts};",
            "use crate::features::bag;",
            "use crate::features::{bag::*};",
            "fn f() -> Vec<u8> { vec![super::bag::parts::size()] }",
        ] {
            let told = ["features/shop/mod.rs:1: shop uses bag, but not its api"];
            assert_eq!(problems("", past, 1), told, "{past}");
        }
    }

    #[test]
    fn a_circle_is_told_with_its_places() {
        let to_bag = "use crate::features::bag::api;";
        let to_shop = "use crate::features::shop::api;";
        let circle =
            "a circle: bag -> shop (features/bag.rs:1), shop -> bag (features/shop/mod.rs:1)";
        assert_eq!(problems(to_shop, to_bag, 2), [circle]);
    }

    /// The file of `mod tests` is not even looked for.
    #[test]
    fn a_test_uses_what_it_likes() {
        let shop = r#"
            // crate::features::bag::parts
            const TEXT: &str = "crate::features::bag::parts";
            #[cfg(test)]
            mod tests;
            #[cfg(test)]
            use crate::features::bag::{parts};
            #[cfg(test)]
            mod more {
                use crate::features::bag::parts;
            }
        "#;
        assert_eq!(problems("", shop, 0), [""; 0]);
    }

    #[test]
    fn uses_outside_the_foundation_only_become_fewer() {
        let shop = "use crate::features::{bag::api, combat::api};";
        assert_eq!(problems("", shop, 1), [""; 0]);
        let more = "1 uses outside the foundation, 0 allowed: \
                    shop -> bag (features/shop/mod.rs:1)";
        assert_eq!(problems("", shop, 0), [more]);
        let fewer = "1 uses outside the foundation: lower OTHER_USES from 2 to that";
        assert_eq!(problems("", shop, 2), [fewer]);
    }

    /// A use that `combat` has of `shop` is told besides the count of all: who
    /// takes one away elsewhere has no room for it.
    #[test]
    fn the_foundation_uses_fewer_and_fewer_features_outside_it() {
        let read = |path: &Path| match path.to_str()? {
            "features/mod.rs" => Some("mod combat; mod progress; mod shop;".to_owned()),
            "features/combat.rs" => {
                Some("use crate::features::{progress::api, shop::api};".to_owned())
            }
            "features/progress.rs" | "features/shop.rs" => Some(String::new()),
            _ => None,
        };
        let told = |its_own| check(read, 1, its_own).unwrap().problems;
        assert_eq!(told(1), [""; 0]);
        let more = "1 uses outside the foundation by the foundation, 0 allowed: \
                    combat -> shop (features/combat.rs:1)";
        assert_eq!(told(0), [more]);
        let fewer = "1 uses outside the foundation by the foundation: lower ITS_OWN from 2 to that";
        assert_eq!(told(2), [fewer]);
    }
}
