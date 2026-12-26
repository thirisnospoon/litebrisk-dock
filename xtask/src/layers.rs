//! Which crates may depend on which (docs/architecture.md).
//!
//! - `domain` and `product` depend on nothing in the workspace.
//! - Library crates (`platform`, `store` and any new one) depend on no workspace crate but
//!   `domain`; only the app, the setup and the tools put them together.
//! - Nothing depends on the app binary.
//! - Only `platform` uses the Windows API directly; everything `unsafe` stays there (the
//!   workspace lints deny `unsafe` everywhere else).

use crate::metadata::Graph;
use crate::{APP, Failure, SETUP};

const TOOLS: &str = "xtask";
const WINDOWS_API: [&str; 3] = ["windows", "windows-core", "windows-sys"];

pub(crate) fn run(args: &[String]) -> Result<(), Failure> {
    if let Some(extra) = args.first() {
        return Err(Failure::Usage(format!(
            "layers takes no arguments, got `{extra}`"
        )));
    }
    let graph = Graph::load()?;
    let broken = check(&graph);
    if broken.is_empty() {
        println!("layers: ok");
        Ok(())
    } else {
        Err(Failure::Check(format!(
            "layers: {} rule(s) broken\n  {}",
            broken.len(),
            broken.join("\n  ")
        )))
    }
}

fn check(graph: &Graph) -> Vec<String> {
    let mut broken = Vec::new();
    for (id, package) in graph.packages.iter().filter(|(_, p)| p.workspace_member) {
        let name = package.name.as_str();
        let reach = graph.reachable(id);
        let members_reached: Vec<&str> = reach
            .iter()
            .filter_map(|d| graph.packages.get(d))
            .filter(|p| p.workspace_member)
            .map(|p| p.name.as_str())
            .collect();

        // A crate not named here is held to the library rule until this table says more.
        let allowed: &[&str] = match name {
            "domain" | "product" => &[],
            APP => &[
                "calendar", "domain", "platform", "product", "scenery", "store", "update",
                "weather",
            ],
            SETUP | "update" => &["domain", "platform", "product"],
            TOOLS => &["domain", "platform", "product", SETUP, "update"],
            _ => &["domain"],
        };
        for member in &members_reached {
            if !allowed.contains(member) {
                broken.push(format!("{name} depends on {member}; it may not"));
            }
        }
        if name != "platform" {
            let direct = graph.normal_deps.get(id).into_iter().flatten();
            for dep in direct.filter_map(|d| graph.packages.get(d)) {
                if WINDOWS_API.contains(&dep.name.as_str()) {
                    broken.push(format!(
                        "{name} uses {} directly; Windows API calls belong in platform",
                        dep.name
                    ));
                }
            }
        }
    }
    broken
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::*;
    use crate::metadata::Package;

    /// A graph of `(name, member, normal dependencies)`.
    fn graph(spec: &[(&str, bool, &[&str])]) -> Graph {
        let mut packages = BTreeMap::new();
        let mut normal_deps = BTreeMap::new();
        for (name, member, deps) in spec {
            packages.insert(
                name.to_string(),
                Package {
                    name: name.to_string(),
                    version: "1.0.0".into(),
                    license: None,
                    repository: None,
                    manifest_dir: std::path::PathBuf::new(),
                    proc_macro: false,
                    workspace_member: *member,
                },
            );
            normal_deps.insert(
                name.to_string(),
                deps.iter().map(|d| d.to_string()).collect::<BTreeSet<_>>(),
            );
        }
        Graph {
            packages,
            normal_deps,
        }
    }

    #[test]
    fn the_intended_layout_passes() {
        let g = graph(&[
            (APP, true, &["platform", "domain", "store"]),
            ("platform", true, &["windows"]),
            ("store", true, &["serde"]),
            ("domain", true, &[]),
            ("product", true, &[]),
            (SETUP, true, &["platform", "product"]),
            (TOOLS, true, &["platform", SETUP]),
            ("windows", false, &[]),
            ("serde", false, &[]),
        ]);
        assert!(check(&g).is_empty(), "{:?}", check(&g));
    }

    #[test]
    fn domain_may_not_use_workspace_crates() {
        let g = graph(&[("domain", true, &["platform"]), ("platform", true, &[])]);
        assert_eq!(check(&g), ["domain depends on platform; it may not"]);
    }

    #[test]
    fn store_may_not_reach_platform_even_indirectly() {
        let g = graph(&[
            ("store", true, &["helper"]),
            ("helper", false, &["platform"]),
            ("platform", true, &[]),
        ]);
        assert_eq!(check(&g), ["store depends on platform; it may not"]);
    }

    #[test]
    fn only_platform_calls_the_windows_api() {
        let g = graph(&[
            ("store", true, &["windows-sys"]),
            ("windows-sys", false, &[]),
        ]);
        assert_eq!(
            check(&g),
            ["store uses windows-sys directly; Windows API calls belong in platform"]
        );
    }

    #[test]
    fn the_setup_may_not_carry_the_app_code() {
        let g = graph(&[(SETUP, true, &["store"]), ("store", true, &[])]);
        assert_eq!(check(&g), ["setup depends on store; it may not"]);
    }

    #[test]
    fn libraries_may_not_depend_on_the_app() {
        let g = graph(&[("platform", true, &[APP]), (APP, true, &[])]);
        assert_eq!(
            check(&g),
            [format!("platform depends on {APP}; it may not")]
        );
    }
}
