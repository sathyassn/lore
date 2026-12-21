//! Lore stands alone: no dependency on other projects, and no code path that
//! writes files, opens a network connection or starts another program.

use std::fs;
use std::path::{Path, PathBuf};

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn locked_packages() -> Vec<String> {
    let lock = fs::read_to_string(workspace().join("Cargo.lock")).expect("Cargo.lock is committed");
    lock.lines()
        .filter_map(|l| l.strip_prefix("name = \""))
        .map(|l| l.trim_end_matches('"').to_string())
        .collect()
}

#[test]
fn no_dependency_on_other_projects() {
    const FORBIDDEN: &[&str] = &[
        "codeflow",
        "agent-fleet",
        "agent_fleet",
        "fleet",
        "cf-acct",
        "cf_acct",
        "agent-ops",
        "agent_ops",
        "workstation",
    ];
    let packages = locked_packages();
    assert!(!packages.is_empty());
    for name in &packages {
        let lower = name.to_lowercase();
        assert!(
            !FORBIDDEN.iter().any(|f| lower.contains(f))
                && lower != "kit"
                && !lower.ends_with("-kit"),
            "forbidden dependency `{name}`"
        );
    }
}

#[test]
fn dependency_set_is_the_reviewed_one() {
    // Changing this list is a dependency decision: record it in an ADR.
    const ALLOWED: &[&str] = &[
        "arraydeque",
        "bitflags",
        "block-buffer",
        "cfg-if",
        "const-oid",
        "cpufeatures",
        "crypto-common",
        "digest",
        "foldhash",
        "hashbrown",
        "hashlink",
        "hybrid-array",
        "itoa",
        "libc",
        "lore-cli",
        "lore-core",
        "memchr",
        "proc-macro2",
        "pulldown-cmark",
        "quote",
        "serde",
        "serde_core",
        "serde_derive",
        "serde_json",
        "sha2",
        "syn",
        "typenum",
        "unicase",
        "unicode-ident",
        "yaml-rust2",
        "zmij",
    ];
    let unexpected: Vec<String> = locked_packages()
        .into_iter()
        .filter(|p| !ALLOWED.contains(&p.as_str()))
        .collect();
    assert!(
        unexpected.is_empty(),
        "unreviewed dependencies: {unexpected:?}"
    );
}

#[test]
fn sources_have_no_write_network_or_process_calls() {
    const BANNED: &[&str] = &[
        "fs::write",
        "File::create",
        "OpenOptions",
        "create_dir",
        "remove_file",
        "remove_dir",
        "fs::rename",
        "fs::copy",
        "set_permissions",
        "hard_link",
        "fs::symlink",
        "symlink_file",
        "symlink_dir",
        "std::net",
        "TcpStream",
        "TcpListener",
        "UdpSocket",
        "process::Command",
        "Command::new",
    ];
    let mut checked = 0;
    for dir in ["crates/lore-core/src", "crates/lore-cli/src"] {
        for entry in fs::read_dir(workspace().join(dir)).expect("source dir") {
            let path = entry.expect("entry").path();
            if path.extension().is_some_and(|e| e == "rs") {
                let text = fs::read_to_string(&path).expect("source");
                for banned in BANNED {
                    assert!(!text.contains(banned), "{} uses `{banned}`", path.display());
                }
                checked += 1;
            }
        }
    }
    assert!(checked >= 8, "only {checked} source files scanned");
}
