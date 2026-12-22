//! The layer check: edges between workspace crates go down, and the crates
//! marked `bevy_frei` have no `bevy` in their normal dependency tree.
//!
//! `cargo metadata`'s resolve graph unifies features over the whole workspace
//! (the client's `packets/bevy` would show up under `server`), so the
//! bevy-free walk follows the declared dependencies and switches on only what
//! the crate itself and its dependencies ask for, as `cargo build -p <crate>`
//! does.

use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Deserialize)]
pub struct Layers {
    #[serde(rename = "crate")]
    crates: Vec<Entry>,
    #[serde(default)]
    erlaubt: Vec<Allowed>,
}

#[derive(Deserialize)]
struct Entry {
    name: String,
    ebene: u8,
    #[serde(default)]
    bevy_frei: bool,
    #[serde(default)]
    soon: bool,
}

#[derive(Deserialize)]
struct Allowed {
    von: String,
    nach: String,
}

#[derive(Deserialize)]
pub struct Metadata {
    packages: Vec<Package>,
    workspace_members: Vec<String>,
    resolve: Resolve,
}

#[derive(Deserialize)]
struct Package {
    id: String,
    name: String,
    #[serde(default)]
    dependencies: Vec<Dependency>,
    #[serde(default)]
    features: BTreeMap<String, Vec<String>>,
}

#[derive(Deserialize)]
struct Dependency {
    name: String,
    rename: Option<String>,
    kind: Option<String>,
    #[serde(default)]
    optional: bool,
    #[serde(default = "yes")]
    uses_default_features: bool,
    #[serde(default)]
    features: Vec<String>,
}

fn yes() -> bool {
    true
}

impl Dependency {
    fn key(&self) -> String {
        self.rename
            .as_deref()
            .unwrap_or(&self.name)
            .replace('-', "_")
    }
}

#[derive(Deserialize)]
struct Resolve {
    nodes: Vec<Node>,
}

#[derive(Deserialize)]
struct Node {
    id: String,
    #[serde(default)]
    deps: Vec<NodeDep>,
}

#[derive(Deserialize)]
struct NodeDep {
    name: String,
    pkg: String,
}

pub struct Report {
    pub problems: Vec<String>,
    crates: usize,
    edges: usize,
}

impl Report {
    pub fn summary(&self) -> String {
        let state = if self.problems.is_empty() {
            "OK"
        } else {
            "FAILED"
        };
        format!(
            "layers: {state} ({} crates, {} edges between them)",
            self.crates, self.edges
        )
    }
}

pub fn check(layers: &Layers, meta: &Metadata) -> Report {
    let by_id: BTreeMap<&str, &Package> =
        meta.packages.iter().map(|p| (p.id.as_str(), p)).collect();
    let members: Vec<&Package> = meta
        .workspace_members
        .iter()
        .filter_map(|id| by_id.get(id.as_str()).copied())
        .collect();
    let level: BTreeMap<&str, &Entry> =
        layers.crates.iter().map(|e| (e.name.as_str(), e)).collect();
    let mut problems = Vec::new();

    for m in &members {
        if !level.contains_key(m.name.as_str()) {
            problems.push(format!(
                "{}: workspace member without an entry in layers.toml",
                m.name
            ));
        }
    }
    let member_names: BTreeSet<&str> = members.iter().map(|m| m.name.as_str()).collect();
    for e in layers.crates.iter().filter(|e| !e.soon) {
        if !member_names.contains(e.name.as_str()) {
            problems.push(format!("{}: in layers.toml but not a workspace member (mark it `soon = true` until it exists)", e.name));
        }
    }

    let mut edges = 0;
    let mut used = BTreeSet::new();
    for from in &members {
        let Some(f) = level.get(from.name.as_str()) else {
            continue;
        };
        for dep in &from.dependencies {
            let Some(t) = level
                .get(dep.name.as_str())
                .filter(|_| member_names.contains(dep.name.as_str()))
            else {
                continue;
            };
            edges += 1;
            let allowed = layers
                .erlaubt
                .iter()
                .find(|a| a.von == from.name && a.nach == dep.name);
            let down = t.ebene < f.ebene || (t.ebene == f.ebene && f.ebene < 3);
            if let Some(a) = allowed {
                used.insert((a.von.as_str(), a.nach.as_str()));
            } else if !down {
                problems.push(format!(
                    "{} (level {}) depends on {} (level {}): edges only go down{}",
                    from.name,
                    f.ebene,
                    dep.name,
                    t.ebene,
                    if f.ebene == 3 {
                        ", and programs do not depend on each other"
                    } else {
                        ""
                    }
                ));
            }
        }
    }
    for a in &layers.erlaubt {
        if !used.contains(&(a.von.as_str(), a.nach.as_str())) {
            problems.push(format!(
                "erlaubt {} -> {}: no such edge any more; remove the entry",
                a.von, a.nach
            ));
        }
    }

    let nodes: BTreeMap<&str, &Node> = meta
        .resolve
        .nodes
        .iter()
        .map(|n| (n.id.as_str(), n))
        .collect();
    for m in &members {
        if level.get(m.name.as_str()).is_some_and(|e| e.bevy_frei) {
            if let Some(path) = bevy_path(m, &by_id, &nodes) {
                problems.push(format!(
                    "{} is bevy_frei but reaches bevy: {}",
                    m.name,
                    path.join(" -> ")
                ));
            }
        }
    }
    Report {
        problems,
        crates: members.len(),
        edges,
    }
}

fn is_bevy(name: &str) -> bool {
    name == "bevy" || name.starts_with("bevy_")
}

/// A normal-dependency path from `root` to a `bevy*` package, if the root
/// built alone with its default features has one.
fn bevy_path(
    root: &Package,
    by_id: &BTreeMap<&str, &Package>,
    nodes: &BTreeMap<&str, &Node>,
) -> Option<Vec<String>> {
    let mut on: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    let mut parent: BTreeMap<&str, &str> = BTreeMap::new();
    on.entry(root.id.as_str())
        .or_default()
        .insert("default".into());
    loop {
        let mut changed = false;
        let snapshot: Vec<(&str, BTreeSet<String>)> =
            on.iter().map(|(k, v)| (*k, v.clone())).collect();
        for (id, enabled) in snapshot {
            let pkg = by_id[id];
            let (active, asked) = activations(pkg, &enabled);
            for dep in pkg.dependencies.iter().filter(|d| d.kind.is_none()) {
                let key = dep.key();
                if dep.optional && !active.contains(&key) {
                    continue;
                }
                let Some(target) = nodes
                    .get(id)
                    .and_then(|n| n.deps.iter().find(|d| d.name.replace('-', "_") == key))
                else {
                    continue;
                };
                let mut want: Vec<String> = dep.features.clone();
                if dep.uses_default_features {
                    want.push("default".into());
                }
                want.extend(asked.get(&key).into_iter().flatten().cloned());
                let new = !on.contains_key(target.pkg.as_str());
                let slot = on.entry(target.pkg.as_str()).or_default();
                let before = slot.len();
                slot.extend(want);
                if new {
                    parent.insert(target.pkg.as_str(), id);
                }
                changed |= new || slot.len() != before;
            }
        }
        if !changed {
            break;
        }
    }
    let hit = on.keys().copied().find(|id| is_bevy(&by_id[id].name))?;
    let mut path = vec![by_id[hit].name.clone()];
    let mut at = hit;
    while let Some(p) = parent.get(at) {
        path.push(by_id[p].name.clone());
        at = p;
    }
    path.reverse();
    Some(path)
}

/// What the enabled features of a package switch on: the optional
/// dependencies (by key) and the features they are asked for (`dep/feat`).
fn activations(
    pkg: &Package,
    enabled: &BTreeSet<String>,
) -> (BTreeSet<String>, BTreeMap<String, BTreeSet<String>>) {
    let mut seen: BTreeSet<String> = BTreeSet::new();
    let mut todo: Vec<String> = enabled.iter().cloned().collect();
    let mut active = BTreeSet::new();
    let mut asked: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    while let Some(f) = todo.pop() {
        if !seen.insert(f.clone()) {
            continue;
        }
        for item in pkg.features.get(&f).into_iter().flatten() {
            if let Some(dep) = item.strip_prefix("dep:") {
                active.insert(dep.replace('-', "_"));
            } else if let Some((dep, feat)) = item.split_once('/') {
                let (dep, weak) = match dep.strip_suffix('?') {
                    Some(d) => (d, true),
                    None => (dep, false),
                };
                let key = dep.replace('-', "_");
                if !weak {
                    active.insert(key.clone());
                }
                asked.entry(key).or_default().insert(feat.to_string());
            } else {
                todo.push(item.clone());
            }
        }
    }
    (active, asked)
}
