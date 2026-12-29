//! Keeps the crate graph equal to or smaller than docs/architecture/deps.toml (ARCHITECTURE.md section 2).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::process::Command;

/// Any crate may use it in tests, and none may ship it.
const TESTKIT: &str = "rove-testkit";

type Allowed = BTreeMap<String, BTreeSet<String>>;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Edge {
    from: String,
    to: String,
    dev: bool,
}

/// Returns one message for each crate without an entry and each internal edge that is not allowed.
fn violations(crates: &BTreeSet<String>, edges: &[Edge], allowed: &Allowed) -> Vec<String> {
    let mut found: Vec<String> = crates
        .iter()
        .filter(|name| !allowed.contains_key(*name))
        .map(|name| format!("{name} has no entry in deps.toml"))
        .collect();
    for Edge { from, to, dev } in edges {
        let internal = crates.contains(to);
        let testkit_in_tests = *dev && to == TESTKIT;
        // A crate without an entry is already reported above.
        let permitted = allowed.get(from).is_none_or(|list| list.contains(to));
        if internal && !testkit_in_tests && !permitted {
            let kind = if *dev { " (dev-dependency)" } else { "" };
            found.push(format!("{from} must not depend on {to}{kind}"));
        }
    }
    found
}

fn parse_allowed(text: &str) -> Allowed {
    let document: toml::Table = text.parse().expect("deps.toml is valid TOML");
    let table = document["allowed"]
        .as_table()
        .expect("[allowed] is a table");
    let names = |list: &toml::Value| {
        let list = list.as_array().expect("an entry is a list");
        list.iter()
            .map(|name| name.as_str().expect("a crate name").to_owned())
            .collect()
    };
    table
        .iter()
        .map(|(name, list)| (name.clone(), names(list)))
        .collect()
}

/// Reads the workspace crates and all their declared dependencies, on every platform and behind every feature.
fn parse_metadata(json: &[u8]) -> (BTreeSet<String>, Vec<Edge>) {
    let metadata: serde_json::Value = serde_json::from_slice(json).expect("cargo metadata is JSON");
    let text = |value: &serde_json::Value| value.as_str().expect("a string").to_owned();
    let mut crates = BTreeSet::new();
    let mut edges = Vec::new();
    // With --no-deps, `packages` holds the workspace members only.
    for package in metadata["packages"].as_array().expect("packages") {
        let from = text(&package["name"]);
        for dependency in package["dependencies"].as_array().expect("dependencies") {
            edges.push(Edge {
                from: from.clone(),
                // `name` is the real crate name, also when the dependency is renamed.
                to: text(&dependency["name"]),
                dev: dependency["kind"] == "dev",
            });
        }
        crates.insert(from);
    }
    (crates, edges)
}

#[test]
fn the_workspace_follows_deps_toml() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let rules = std::fs::read_to_string(root.join("docs/architecture/deps.toml")).unwrap();
    let output = Command::new(env!("CARGO"))
        .args(["metadata", "--no-deps", "--format-version", "1"])
        .current_dir(&root)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );

    let (crates, edges) = parse_metadata(&output.stdout);
    assert!(
        crates.contains(TESTKIT),
        "cargo metadata did not list this workspace"
    );
    let found = violations(&crates, &edges, &parse_allowed(&rules));
    assert!(
        found.is_empty(),
        "docs/architecture/deps.toml is violated:\n{}",
        found.join("\n")
    );
}

mod rules {
    use super::*;

    const RULES: &str = r#"
        [allowed]
        rove-types = []
        rove-db = ["rove-types"]
        rove-net = ["rove-types"]
        rove-testkit = ["rove-types"]
    "#;

    fn check(edges: &[(&str, &str, bool)]) -> Vec<String> {
        let allowed = parse_allowed(RULES);
        let crates = allowed.keys().cloned().collect();
        let edge = |&(from, to, dev): &(&str, &str, bool)| Edge {
            from: from.to_owned(),
            to: to.to_owned(),
            dev,
        };
        violations(
            &crates,
            &edges.iter().map(edge).collect::<Vec<_>>(),
            &allowed,
        )
    }

    #[test]
    fn allowed_and_external_edges_pass() {
        assert!(
            check(&[
                ("rove-db", "rove-types", false),
                ("rove-db", "rusqlite", false)
            ])
            .is_empty()
        );
    }

    #[test]
    fn a_forbidden_edge_is_caught() {
        assert_eq!(
            check(&[("rove-db", "rove-net", false)]),
            ["rove-db must not depend on rove-net"]
        );
        assert_eq!(check(&[("rove-types", "rove-db", false)]).len(), 1);
    }

    #[test]
    fn a_forbidden_dev_edge_is_caught() {
        assert_eq!(
            check(&[("rove-db", "rove-net", true)]),
            ["rove-db must not depend on rove-net (dev-dependency)"]
        );
    }

    #[test]
    fn testkit_is_for_tests_only() {
        assert!(check(&[("rove-types", TESTKIT, true)]).is_empty());
        assert_eq!(check(&[("rove-types", TESTKIT, false)]).len(), 1);
    }

    #[test]
    fn a_crate_without_an_entry_is_caught() {
        let crates = BTreeSet::from(["rove-new".to_owned()]);
        assert_eq!(
            violations(&crates, &[], &Allowed::new()),
            ["rove-new has no entry in deps.toml"]
        );
    }

    #[test]
    fn metadata_is_read_with_kinds_and_real_names() {
        let json = br#"{"packages": [{"name": "rove-db", "dependencies": [
            {"name": "rove-types", "kind": null, "rename": "types"},
            {"name": "rove-testkit", "kind": "dev", "rename": null},
            {"name": "rove-net", "kind": "build", "rename": null}
        ]}]}"#;
        let (crates, edges) = parse_metadata(json);
        assert_eq!(crates, BTreeSet::from(["rove-db".to_owned()]));
        let seen: Vec<_> = edges
            .iter()
            .map(|edge| (edge.to.as_str(), edge.dev))
            .collect();
        assert_eq!(
            seen,
            [
                ("rove-types", false),
                ("rove-testkit", true),
                ("rove-net", false)
            ]
        );
    }
}
