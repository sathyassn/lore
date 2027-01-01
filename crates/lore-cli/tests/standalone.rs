//! Lore stands alone: no dependency on other projects, no network or process
//! calls anywhere, and only named files of `lore-edit` change a file.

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
        "errno", // of rustix
        "foldhash",
        "hashbrown",
        "hashlink",
        "hybrid-array",
        "itoa",
        "libc",
        "linux-raw-sys", // of rustix, on Linux
        "lore-cli",
        "lore-core",
        "lore-edit",
        "memchr",
        "proc-macro2",
        "pulldown-cmark",
        "quote",
        "rustix", // ADR-0004
        "serde",
        "serde_core",
        "serde_derive",
        "serde_json",
        "sha2",
        "syn",
        "typenum",
        "unicase",
        "unicode-ident",
        "windows-link", // of rustix, only locked: Lore takes rustix on Unix alone
        "windows-sys",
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
        "OFlags::CREATE",
        "OFlags::RDWR",
        "OFlags::TRUNC",
        "OFlags::WRONLY",
        "RenameFlags",
        "chmodat",
        "fchown",
        "linkat",
        "mkdirat",
        "renameat",
        "fclonefileat",
        "setxattr",
        "removexattr",
        "std::net",
        "TcpStream",
        "TcpListener",
        "UdpSocket",
        "process::Command",
        "Command::new",
    ];
    // The files of `lore-edit` that may change files, one row for each, and how
    // often each word stands there. The words stand nowhere else: `lore-core`,
    // `lore-cli` and every other file of `lore-edit` are read-only.
    const MAY_WRITE: &[(&str, &[(&str, usize)])] = &[
        // What `write_outputs` needs to write an output beside its place in
        // the folder that it holds open, and to put it there.
        (
            "outputs.rs",
            &[
                ("create_dir", 1),      // elsewhere than on Unix: a folder still to make
                ("mkdirat", 2),         // its import and a folder still to make
                ("OFlags::CREATE", 1),  // a new file in the open folder
                ("OFlags::WRONLY", 2),  // the same, and the check of the right to write
                ("OpenOptions", 2),     // elsewhere than on Unix: the same two
                ("set_permissions", 5), // through the open file, its callers, back to private
                ("linkat", 4),          // the name of a new output; `unlinkat` twice
                ("renameat", 4),        // the exchange and the move aside, with imports
                ("RenameFlags", 4),     // the same
                ("hard_link", 1),       // elsewhere than on Unix
                ("remove_file", 1),     // elsewhere than on Unix
                ("fchown", 1),          // a replaced output keeps its group
            ],
        ),
        // What `replace` and `create` need: a new content beside its place, the
        // exchange with the old document, and nothing left behind. `renew`
        // moves a new record of an unfinished run over the old one. A move
        // also takes an old document away or changes only its capitals.
        (
            "write.rs",
            &[
                ("OpenOptions", 4),     // its import, a check, a new file and its mode
                ("fclonefileat", 2),    // macOS: the new file as a clone of the document
                ("fs::rename", 3),      // `renew`, Linux O_TMPFILE renew, and another spelling
                ("hard_link", 5),       // new doc, journal fallback, trial, second name; elsewhere
                ("renameat", 3),        // its import, the exchange, a name that is free
                ("RenameFlags", 3),     // the same
                ("OFlags::CREATE", 1),  // the try whether a folder can be written
                ("OFlags::RDWR", 1),    // verify and rewrite a recorded journal staging file
                ("OFlags::WRONLY", 3),  // the try, the clone, and Linux O_TMPFILE journal
                ("linkat", 6),          // `unlinkat` twice; second name; Linux O_TMPFILE publish
                ("set_permissions", 1), // through the open file only
                ("removexattr", 1),     // Linux: no access list from the folder
                ("fchown", 1),          // the new file keeps the group of the document
                ("create_dir", 1),
                ("remove_file", 2), // a file moved aside, or judged in place
                ("remove_dir", 1),
            ],
        ),
        // These write only through `write.rs`. Their unit tests stop a run at
        // every step and need files for that.
        ("relocate.rs", &[]),
        ("fix.rs", &[]),
        ("adopt.rs", &[]),
        // The same holds for a put and a replace.
        ("put.rs", &[]),
        // The record of a run; its unit test leaves files of a stopped run.
        ("record.rs", &[]),
    ];

    let mut callers = 0;
    let mut outputs = None;
    let mut writers = 0;
    for (name, at_least) in [("lore-core", 9), ("lore-edit", 6), ("lore-cli", 5)] {
        let mut checked = 0;
        let folder = workspace().join("crates").join(name).join("src");
        for entry in fs::read_dir(folder).expect("source folder") {
            let path = entry.expect("entry").path();
            assert!(!path.is_dir(), "{} is not scanned", path.display());
            let mut text = fs::read_to_string(&path).expect("source file");
            let row = MAY_WRITE
                .iter()
                .find(|(file, _)| name == "lore-edit" && path.ends_with(file));
            if row.is_some() {
                writers += 1;
                // Its unit tests are not part of the command. They come last.
                let (shipped, tests) = text
                    .split_once("\n#[cfg(test)]\nmod tests {\n")
                    .expect("a file that may write ends with its unit tests");
                let outer = |line: &&str| !line.is_empty() && !line.starts_with(' ');
                assert!(
                    tests.lines().filter(outer).eq(["}"]),
                    "code after the tests"
                );
                text = shipped.to_string();
            }
            for banned in BANNED {
                let known = row.and_then(|(_, words)| words.iter().find(|(w, _)| w == banned));
                let allowed = known.map_or(0, |(_, n)| *n);
                let found = text.matches(banned).count();
                assert_eq!(found, allowed, "`{banned}` in {}", path.display());
            }
            if row.is_some_and(|(file, _)| *file == "outputs.rs") {
                outputs = Some(text);
            } else {
                callers += text.matches("write_outputs(").count();
            }
            checked += 1;
        }
        assert!(
            checked >= at_least,
            "only {checked} files of {name} scanned"
        );
    }
    assert_eq!(writers, MAY_WRITE.len(), "a named file is missing");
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
            "pub struct Outputs",
            "pub fn open",
            // Reads only, through the folders that `open` holds.
            "pub fn look",
            // Reads only, and checks whether each output still matches.
            "pub fn changed",
            // Lets go of outputs that would not change.
            "pub fn only",
            "pub type Found",
            "pub fn write_outputs"
        ]
    );
    assert_eq!(callers, 1, "calls of write_outputs");
}
