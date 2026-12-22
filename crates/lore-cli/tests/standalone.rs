//! Lore stands alone: no dependency on other projects, no network or process
//! calls anywhere, and `lore-core` stays strictly read-only.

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
    const BANNED_CORE: &[&str] = &[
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
    // What `write_outputs` needs to write an output beside its place and move
    // it there, and how often each word stands in its file, `outputs.rs`. They
    // stand nowhere else; for the rest the command line is as read-only as the
    // core.
    const IN_OUTPUTS: &[(&str, usize)] = &[
        ("create_dir", 1),
        ("File::create", 1),
        ("OpenOptions", 3), // one function: its type, its value, its mode
        ("set_permissions", 1),
        ("fs::rename", 1),
        ("hard_link", 1),
        ("remove_file", 1),
    ];

    let mut core_checked = 0;
    for entry in fs::read_dir(workspace().join("crates/lore-core/src")).expect("core src") {
        let path = entry.expect("entry").path();
        if path.extension().is_some_and(|e| e == "rs") {
            let text = fs::read_to_string(&path).expect("core source");
            for banned in BANNED_CORE {
                assert!(!text.contains(banned), "{} uses `{banned}`", path.display());
            }
            core_checked += 1;
        }
    }
    assert!(
        core_checked >= 9,
        "only {core_checked} core source files scanned"
    );

    let mut callers = 0;
    let mut outputs = None;
    for entry in fs::read_dir(workspace().join("crates/lore-cli/src")).expect("cli src") {
        let path = entry.expect("entry").path();
        assert!(!path.is_dir(), "{} is not scanned", path.display());
        let mut text = fs::read_to_string(&path).expect("cli source");
        let is_outputs = path.ends_with("outputs.rs");
        if is_outputs {
            // Its unit tests are not part of the command. They come last.
            let (shipped, tests) = text
                .split_once("\n#[cfg(test)]\nmod tests {\n")
                .expect("outputs.rs ends with its unit tests");
            let outer = |line: &&str| !line.is_empty() && !line.starts_with(' ');
            assert!(
                tests.lines().filter(outer).eq(["}"]),
                "code after the tests"
            );
            text = shipped.to_string();
        }
        for banned in BANNED_CORE {
            let known = IN_OUTPUTS.iter().find(|(word, _)| word == banned);
            let allowed = known.filter(|_| is_outputs).map_or(0, |(_, n)| *n);
            let found = text.matches(banned).count();
            assert_eq!(found, allowed, "`{banned}` in {}", path.display());
        }
        if is_outputs {
            outputs = Some(text);
        } else {
            callers += text.matches("write_outputs(").count();
        }
    }
    // Only `write_outputs` leads to those calls, and only one place calls it.
    let outputs = outputs.expect("outputs.rs was scanned");
    let public: Vec<&str> = outputs
        .lines()
        .map(str::trim_start)
        .filter(|line| line.starts_with("pub"))
        .map(|line| line.split(['(', ':', '=']).next().unwrap_or_default())
        .map(str::trim_end)
        .collect();
    assert_eq!(
        public,
        [
            "pub const ONE_FILE",
            "pub fn is_same_file",
            "pub type FileId",
            "pub fn file_id",
            "pub fn write_outputs"
        ]
    );
    assert_eq!(callers, 1, "calls of write_outputs");
}
