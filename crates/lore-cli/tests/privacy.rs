//! Integration and journey tests for Slice 3: `lore privacy`.

mod common;

use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::{doc, lore, scratch, snapshot, write, CONFIG};

/// Cleans up its scratch folder on drop so synthetic secret test fixtures do
/// not linger under `target/tmp/` for `gitleaks dir .` after `cargo test`.
struct TempDir(PathBuf);

impl TempDir {
    fn new(name: &str) -> Self {
        Self(scratch(name))
    }
}

impl Deref for TempDir {
    type Target = Path;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl AsRef<Path> for TempDir {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn privacy_cmd(root: &Path, extra: &[&str]) -> common::Output {
    let mut args: Vec<OsString> = vec!["privacy".into(), root.into()];
    args.extend(extra.iter().map(Into::into));
    lore(args)
}

fn synthetic_secrets() -> (String, String, String, String, String, String, String) {
    // Assemble synthetic test tokens dynamically so repository secret scanners
    // never mistake test fixtures for real credentials.
    let ghp = format!("{}{}", "ghp_", "0123456789abcdefghij0123456789ABCDEF");
    let gho = format!("{}{}", "gho_", "zyxwvutsrqponmlkjihg9876543210FEDCBA");
    let pat = format!("{}{}", "github_pat_", "11AAAAAA00000000000000_bbbbbbbbbbbb");
    let glp = format!("{}{}", "glpat-", "abc123DEF456ghi789JKL012");
    let sk = format!("{}{}", "sk-", "proj-AbCdEf0123456789GhIjKlMnOpQr");
    let aws = format!("{}{}", "AKIA", "0123456789ABCDEF");
    let pem = format!("{}{}", "-----BEGIN RSA ", "PRIVATE KEY-----");
    (ghp, gho, pat, glp, sk, aws, pem)
}

fn clean_tree(name: &str) -> TempDir {
    let root = TempDir::new(name);
    write(&root, "lore.json", CONFIG);
    write(
        &root,
        "README.md",
        doc("# Home\n\nPlaceholder paths like `/Users/<name>/`, `/home/$USER/` and `C:\\Users\\<name>\\` are safe.\nPublic docs use RFC 5737 `192.0.2.10` and `127.0.0.1`.\n"),
    );
    root
}

#[test]
fn privacy_help_and_bad_arguments() {
    let help = lore(["privacy", "--help"]);
    assert_eq!(help.code, 0);
    assert!(
        help.stdout.starts_with("usage: lore privacy"),
        "{}",
        help.stdout
    );
    for stated in ["*.md and *.markdown", "exact address, glob or CIDR"] {
        assert!(help.stdout.contains(stated), "{stated}: {}", help.stdout);
    }

    let root = clean_tree("privacy-bad-args");
    let r = root.to_str().unwrap();
    let missing_parent = TempDir::new("privacy-missing-parent");
    let missing_tree = missing_parent.join("missing");
    let missing_cfg_dir = TempDir::new("privacy-missing-cfg");
    let missing_cfg = missing_cfg_dir.join("nope.json");

    for args in [
        vec!["privacy", r, "--bogus"],
        vec!["privacy", r, "--format"],
        vec!["privacy", r, "--format", "yaml"],
        vec!["privacy", r, "--config"],
        vec!["privacy", r, "--config="],
        vec!["privacy", r, "--config", missing_cfg.to_str().unwrap()],
        vec!["privacy", r, "--allow-email"],
        vec!["privacy", r, "--allow-email", ""],
        vec!["privacy", r, "--allow-email", "a/b@example.com"],
        vec!["privacy", r, "--allow-email", "[bad"],
        vec!["privacy", r, "--allow-private-ip"],
        vec!["privacy", r, "--allow-private-ip", ""],
        vec!["privacy", r, "--allow-private-ip", "10.0.0.0/33"],
        vec!["privacy", r, "--allow-private-ip", "[bad"],
        vec!["privacy", r, "--reveal-paths=yes"],
        vec!["privacy", r, "extra-arg"],
        vec!["privacy", missing_tree.to_str().unwrap()],
    ] {
        let out = lore(&args);
        assert_eq!(
            out.code, 2,
            "{args:?}: stdout={} stderr={}",
            out.stdout, out.stderr
        );
        assert!(out.stdout.is_empty(), "{args:?}");
        assert!(out.stderr.starts_with("lore: "), "{args:?}: {}", out.stderr);
    }

    // Malformed lore.json in the tree is exit 2.
    let bad_cfg = TempDir::new("privacy-malformed-config");
    write(
        &bad_cfg,
        "lore.json",
        r#"{"types": [], "privacy": {"bad": []}}"#,
    );
    write(&bad_cfg, "README.md", "# Hi\n");
    let out = privacy_cmd(&bad_cfg, &[]);
    assert_eq!(out.code, 2);
    assert!(out.stderr.contains("unknown key `bad`"), "{}", out.stderr);
}

#[test]
fn errors_hide_paths_unless_revealed() {
    let base = TempDir::new("privacy-error-paths");
    write(&base, "client-folder/file.md", "# File\n");
    write(&base, "client-folder/bad.json", "{ nope");
    write(&base, "client-folder/binary.json", [0xff, 0xfe]);
    write(&base, "bad-tree/client-folder/lore.json", "[]");
    let tree = base.join("client-folder").to_str().unwrap().to_string();
    let bad_tree = base.join("bad-tree/client-folder");
    let bad_tree = bad_tree.to_str().unwrap().to_string();

    for args in [
        vec![format!("{tree}/missing")],
        vec![format!("{tree}/file.md")],
        vec![bad_tree],
        vec![tree.clone(), format!("--config={tree}/missing.json")],
        vec![tree.clone(), format!("--config={tree}/bad.json")],
        vec![tree.clone(), format!("--config={tree}/binary.json")],
        vec![tree.clone(), format!("{tree}/second")],
    ] {
        let mut args: Vec<&str> = args.iter().map(String::as_str).collect();
        args.insert(0, "privacy");
        let hidden = lore(&args);
        assert_eq!(hidden.code, 2, "{args:?}: {}", hidden.stderr);
        assert!(
            !hidden.stderr.contains("client-folder"),
            "{args:?}: {}",
            hidden.stderr
        );
        assert!(hidden.stderr.contains("path#"), "{}", hidden.stderr);

        args.insert(1, "--reveal-paths");
        let revealed = lore(&args);
        assert_eq!(revealed.code, 2, "{args:?}");
        assert!(
            revealed.stderr.contains("client-folder"),
            "{args:?}: {}",
            revealed.stderr
        );
    }

    // A mistyped option is named without its value.
    let out = lore(["privacy", &format!("--confg={tree}/lore.json")]);
    assert_eq!(out.code, 2);
    assert!(out.stderr.contains("`--confg`"), "{}", out.stderr);
    assert!(!out.stderr.contains("client-folder"), "{}", out.stderr);
}

#[test]
fn errors_hide_bad_values_unless_revealed() {
    let root = clean_tree("privacy-error-values");
    let tree = root.to_str().unwrap();
    let mut cases: Vec<Vec<String>> = [
        "--format=/srv/client-folder",
        "--allow-email=client-folder/x@corp.test",
        "--allow-email=[client-folder",
        "--allow-private-ip=client-folder/8",
        "--allow-private-ip=[client-folder",
        "-/srv/client-folder",
    ]
    .iter()
    .map(|arg| vec![arg.to_string()])
    .collect();
    let doc_type = r#""types": [{"name": "doc", "include": ["**/*.md"], "max_age_days": 1}]"#;
    let configs = [
        r#"{"types": [{"name": "d", "include": ["[client-folder"], "max_age_days": 1}]}"#.into(),
        format!(r#"{{{doc_type}, "exclude": ["client-folder//x"]}}"#),
        format!(r#"{{{doc_type}, "entry_points": ["client-folder/{{a"]}}"#),
        format!(r#"{{{doc_type}, "/srv/client-folder": 1}}"#),
        format!(r#"{{{doc_type}, "privacy": {{"allow_paths": ["[client-folder"]}}}}"#),
        format!(r#"{{{doc_type}, "privacy": {{"allow_emails": ["client-folder/a"]}}}}"#),
        format!(r#"{{{doc_type}, "privacy": {{"allow_private_ips": ["client-folder/8"]}}}}"#),
        r#"{"types": [{"name": "a/client-folder", "include": ["a"], "max_age_days": 1},
            {"name": "a/client-folder", "include": ["b"], "max_age_days": 1}]}"#
            .into(),
    ];
    let folder = TempDir::new("privacy-error-values-config");
    for (n, text) in configs.iter().enumerate() {
        write(&folder, &format!("{n}.json"), text);
        let path = folder.join(format!("{n}.json"));
        cases.push(vec![format!("--config={}", path.to_str().unwrap())]);
    }

    let mut wrong = Vec::new();
    for case in &cases {
        let mut args = vec!["privacy", tree];
        args.extend(case.iter().map(String::as_str));
        let hidden = lore(&args);
        args.push("--reveal-paths");
        let revealed = lore(&args);
        let right = hidden.code == 2
            && hidden.stderr.contains("path#")
            && !hidden.stderr.contains("client-folder")
            && revealed.code == 2
            && revealed.stderr.contains("client-folder");
        if !right {
            let first = |text: &str| text.lines().next().unwrap_or_default().to_string();
            wrong.push((first(&hidden.stderr), first(&revealed.stderr)));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn reveal_paths_as_the_value_of_an_option_reveals_nothing() {
    let bad = "--format=/srv/client-folder";
    let mut wrong = Vec::new();
    for option in [
        "--format",
        "--config",
        "--allow-email",
        "--allow-private-ip",
    ] {
        let hidden = lore(["privacy", bad, option, "--reveal-paths"]);
        let revealed = lore(["privacy", bad, option, "x", "--reveal-paths"]);
        if hidden.stderr.contains("client-folder") || !revealed.stderr.contains("client-folder") {
            wrong.push(option);
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

#[test]
fn detects_all_categories_and_never_echoes_raw_secrets() {
    let root = TempDir::new("privacy-all-categories");
    write(&root, "lore.json", CONFIG);
    let (ghp, gho, pat, glp, sk, aws, pem) = synthetic_secrets();

    write(
        &root,
        "notes/leaks.md",
        format!(
            "\
---
owner: alice.personal@private-corp.test
status: active
source: synthetic
last_reviewed: 2026-06-01
---

# Leaks

Tailscale: https://laptop-01.tail0test.ts.net/metrics
CGNAT: 100.77.12.34
RFC1918: 10.22.33.44 and 172.20.5.6 and 192.168.42.99
macOS: /Users/alice/projects/lore
Linux: /home/opsuser/deploy.sh
Windows: C:\\Users\\winadmin\\secrets.txt
GitHub: {ghp} {gho} {pat}
GitLab: {glp}
API: {sk}
AWS: {aws}
{pem}
"
        ),
    );

    let before = snapshot(&root);

    let text_redacted = privacy_cmd(&root, &[]);
    let text_revealed = privacy_cmd(&root, &["--reveal-paths"]);
    let json_redacted = privacy_cmd(&root, &["--format", "json"]);
    let json_revealed = privacy_cmd(&root, &["--format", "json", "--reveal-paths"]);

    for out in [
        &text_redacted,
        &text_revealed,
        &json_redacted,
        &json_revealed,
    ] {
        assert_eq!(out.code, 1, "{}", out.stderr);
        assert!(out.stderr.is_empty(), "{}", out.stderr);
    }

    // Zero writes.
    assert_eq!(snapshot(&root), before);

    // Default outputs redact file paths; --reveal-paths shows them.
    assert!(!text_redacted.stdout.contains("notes/leaks.md"));
    assert!(!json_redacted.stdout.contains("notes/leaks.md"));
    assert!(text_revealed.stdout.contains("notes/leaks.md"));
    assert!(json_revealed.stdout.contains("notes/leaks.md"));

    // NEVER echo raw secrets, usernames, Tailscale hostnames, IP host octets or emails,
    // even when --reveal-paths is passed!
    let forbidden_literals = [
        ghp.as_str(),
        gho.as_str(),
        pat.as_str(),
        glp.as_str(),
        sk.as_str(),
        aws.as_str(),
        pem.as_str(),
        "0123456789",
        "zyxwvutsrq",
        "AbCdEf",
        "laptop-01.tail0test",
        "100.77.12.34",
        "10.22.33.44",
        "172.20.5.6",
        "192.168.42.99",
        "alice",
        "opsuser",
        "winadmin",
        "alice.personal",
        "private-corp.test",
    ];
    for out in [
        &text_redacted,
        &text_revealed,
        &json_redacted,
        &json_revealed,
    ] {
        for literal in forbidden_literals {
            assert!(
                !out.stdout.contains(literal),
                "raw sensitive literal `{literal}` leaked into output:\n{}",
                out.stdout
            );
        }
    }

    // Verify canonical lore-privacy/v1 JSON structure and counts.
    let parsed: serde_json::Value = serde_json::from_str(&json_revealed.stdout).unwrap();
    let mut canonical = serde_json::to_string_pretty(&parsed).unwrap();
    canonical.push('\n');
    assert_eq!(json_revealed.stdout, canonical);

    assert_eq!(parsed["schema"], "lore-privacy/v1");
    assert_eq!(parsed["paths"], "revealed");
    assert_eq!(parsed["summary"]["files"], 1);
    assert_eq!(parsed["summary"]["findings"], 16);
    assert_eq!(parsed["summary"]["by_category"]["input"], 0);
    assert_eq!(parsed["summary"]["by_category"]["network"], 5);
    assert_eq!(parsed["summary"]["by_category"]["path"], 3);
    assert_eq!(parsed["summary"]["by_category"]["secret"], 7);
    assert_eq!(parsed["summary"]["by_category"]["email"], 1);

    // Deterministic across runs.
    let second = privacy_cmd(&root, &["--format", "json"]);
    assert_eq!(second.stdout_bytes, json_redacted.stdout_bytes);
}

#[test]
fn allowlists_in_cli_and_config_suppress_expected_matches() {
    let root = TempDir::new("privacy-allowlists");
    write(
        &root,
        "lore.json",
        r#"{
  "types": [{"name": "doc", "include": ["**/*.md"], "max_age_days": 365}],
  "exclude": ["excluded/**"],
  "privacy": {
    "allow_emails": ["*@example.com"],
    "allow_private_ips": ["10.0.0.0/24"],
    "allow_paths": ["fixtures/**"]
  }
}"#,
    );
    write(
        &root,
        "README.md",
        doc(
            "# Networking\n\nAllowed email: docs@example.com\nCLI-allowed email: ops@acme.test\nAllowed CIDR IP: 10.0.0.42\nCLI-allowed IP: 192.168.9.5\n",
        ),
    );
    write(
        &root,
        "fixtures/synthetic.md",
        doc("Fixture IP 192.168.1.1 and /Users/fixtureuser/repo\n"),
    );
    write(
        &root,
        "excluded/draft.md",
        "Draft IP 172.16.0.9 and /home/draftuser/src\n",
    );

    // Without CLI allowlists, only the two non-config-allowed items in README.md fire.
    let partial = privacy_cmd(&root, &["--format", "json", "--reveal-paths"]);
    assert_eq!(partial.code, 1, "{}", partial.stderr);
    let parsed: serde_json::Value = serde_json::from_str(&partial.stdout).unwrap();
    assert_eq!(parsed["summary"]["files"], 1);
    assert_eq!(parsed["summary"]["findings"], 2);
    assert_eq!(parsed["summary"]["by_category"]["email"], 1);
    assert_eq!(parsed["summary"]["by_category"]["network"], 1);

    // With CLI allowlists (including inline --flag=value form) matching the remaining two, exit 0 clean!
    let clean = privacy_cmd(
        &root,
        &[
            "--allow-email=*@acme.test",
            "--allow-private-ip=192.168.9.*",
            "--format",
            "json",
        ],
    );
    assert_eq!(clean.code, 0, "{}{}", clean.stdout, clean.stderr);
    let clean_json: serde_json::Value = serde_json::from_str(&clean.stdout).unwrap();
    assert_eq!(clean_json["summary"]["findings"], 0);

    // A lore.json with a `privacy` block remains compatible with `lore check` and `lore index`.
    let check_out = common::check(&root, &["--format", "json"]);
    assert_eq!(check_out.code, 1, "{}", check_out.stderr);
    let index_out = lore([
        "index".as_ref(),
        root.as_os_str(),
        "--as-of".as_ref(),
        common::AS_OF.as_ref(),
        "--format".as_ref(),
        "json".as_ref(),
    ]);
    // fixtures/synthetic.md is an orphan so index exits 1 (not 2 config error).
    assert_eq!(index_out.code, 1, "{}", index_out.stderr);
}

#[test]
fn works_with_and_without_lore_json_and_respects_scope() {
    // Tree with NO lore.json scans .md and .markdown files, skips .txt and .git.
    let root = TempDir::new("privacy-no-config");
    write(&root, "README.md", "# Clean\n\nNo leaks here.\n");
    write(&root, "notes/info.markdown", "Contact leak@corp.test\n");
    write(&root, "notes/ignored.txt", "Ignored /Users/alice/secret\n");
    write(&root, ".git/notes.md", "Git internal /Users/alice/secret\n");

    let out = privacy_cmd(&root, &["--format", "json", "--reveal-paths"]);
    assert_eq!(out.code, 1, "{}", out.stderr);
    let parsed: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(parsed["summary"]["files"], 2);
    assert_eq!(parsed["summary"]["findings"], 1);
    assert_eq!(parsed["findings"][0]["path"], "notes/info.markdown");
    assert_eq!(parsed["findings"][0]["code"], "email-address");

    // Default PATH is current working directory.
    let cwd_clean = clean_tree("privacy-cwd");
    let cwd_out = std::process::Command::new(env!("CARGO_BIN_EXE_lore"))
        .args(["privacy", "--format", "json"])
        .current_dir(&cwd_clean)
        .output()
        .unwrap();
    assert_eq!(
        cwd_out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&cwd_out.stderr)
    );
    let cwd_json: serde_json::Value = serde_json::from_slice(&cwd_out.stdout).unwrap();
    assert_eq!(cwd_json["schema"], "lore-privacy/v1");
    assert_eq!(cwd_json["summary"]["files"], 1);
    assert_eq!(cwd_json["summary"]["findings"], 0);
}

#[cfg(unix)]
#[test]
fn symlink_safety_non_utf8_and_oversized_files() {
    use std::os::unix::fs::symlink;

    let outside = TempDir::new("privacy-outside-secret");
    let (ghp, _, _, _, _, _, _) = synthetic_secrets();
    write(
        &outside,
        "external.md",
        format!("External secret {ghp} and /Users/outside/x\n"),
    );

    let root = TempDir::new("privacy-safety");
    write(
        &root,
        "lore.json",
        r#"{
  "types": [{"name": "doc", "include": ["**/*.md"], "max_age_days": 365}],
  "max_file_bytes": 128
}"#,
    );
    // Clean document with UTF-8 BOM and CRLF endings.
    write(&root, "README.md", "\u{feff}# Clean\r\n\r\nSafe text.\r\n");
    // Symlink pointing outside the tree -> must NEVER be followed or read.
    symlink(outside.join("external.md"), root.join("linked-secret.md")).unwrap();
    // Directory symlink loop -> must NEVER hang.
    symlink(&root, root.join("loop-dir")).unwrap();
    // Oversized file -> reported as input/file-too-large and never scanned.
    write(&root, "big.md", format!("{}\n{ghp}\n", "a".repeat(200)));
    // Non-UTF-8 file -> reported as input/not-utf8.
    write(&root, "bad.md", b"# Bad\n\xff\xfe\n");

    let before = snapshot(&root);
    let out = privacy_cmd(&root, &["--format", "json", "--reveal-paths"]);
    assert_eq!(out.code, 1, "{}", out.stderr);
    assert_eq!(snapshot(&root), before);

    let parsed: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    // Only regular in-scope files README.md, bad.md, big.md are counted (symlinks skipped).
    assert_eq!(parsed["summary"]["files"], 3);
    assert_eq!(parsed["summary"]["findings"], 2);
    assert_eq!(parsed["summary"]["by_category"]["input"], 2);
    assert_eq!(parsed["summary"]["by_category"]["secret"], 0);
    assert_eq!(parsed["findings"][0]["path"], "bad.md");
    assert_eq!(parsed["findings"][0]["code"], "not-utf8");
    assert_eq!(parsed["findings"][1]["path"], "big.md");
    assert_eq!(parsed["findings"][1]["code"], "file-too-large");
    assert!(!out.stdout.contains(&ghp));
}

#[cfg(unix)]
#[test]
fn a_symlinked_root_or_default_config_is_refused() {
    use std::os::unix::fs::symlink;

    let outside = clean_tree("privacy-symlink-outside");
    let base = TempDir::new("privacy-symlink-root");
    symlink(&*outside, base.join("tree")).unwrap();
    let link = base.join("tree");
    for root in [link.clone(), link.join(""), link.join(".")] {
        let out = privacy_cmd(&root, &[]);
        assert_eq!(out.code, 2, "{root:?}: {}{}", out.stdout, out.stderr);
        assert!(out.stdout.is_empty(), "{root:?}");
        assert!(out.stderr.contains("symbolic link"), "{}", out.stderr);
    }
    let err = lore_core::privacy::scan(&link, None, &Default::default())
        .expect_err("scan refuses a symlinked root");
    assert!(err.to_string().contains("symbolic link"), "{err}");

    // A folder above the root may be a link: the tree is still the one named.
    write(&outside, "docs/page.md", "# Page\n");
    assert_eq!(privacy_cmd(&link.join("docs"), &[]).code, 0);

    // An outside config could switch the scan off for every file.
    let tree = TempDir::new("privacy-symlink-config");
    write(&tree, "README.md", "Contact leak@corp.test\n");
    write(&outside, "off.json", r#"{"types": []}"#);
    symlink(outside.join("off.json"), tree.join("lore.json")).unwrap();
    let out = privacy_cmd(&tree, &[]);
    assert_eq!(out.code, 2, "{}{}", out.stdout, out.stderr);
    assert!(out.stderr.contains("symbolic link"), "{}", out.stderr);
    // Naming that config is a choice, so it is used.
    let named = outside.join("off.json");
    let out = privacy_cmd(&tree, &["--config", named.to_str().unwrap()]);
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
}

#[test]
fn privacy_scan_fix_rescan_journey() {
    // End-to-end journey:
    // 1. Scan a dirty documentation tree -> exit 1 with redacted JSON and text reports.
    // 2. Verify repeat JSON run is byte-identical and tree is untouched.
    // 3. Remediate leaked secrets/paths/network literals and add an email allowlist.
    // 4. Rescan -> exit 0 with 0 findings.
    let root = TempDir::new("privacy-journey");
    write(
        &root,
        "lore.json",
        r#"{
  "types": [{"name": "doc", "include": ["**/*.md"], "max_age_days": 365}]
}"#,
    );
    let (ghp, _, _, _, _, aws, _) = synthetic_secrets();
    write(
        &root,
        "README.md",
        doc("# Runbook\n\nSee [Deploy](deploy.md).\n"),
    );
    write(
        &root,
        "deploy.md",
        doc(&format!(
            "# Deploy\n\nHost: node.tail0test.ts.net (100.64.5.10 / 192.168.1.20)\nPath: /Users/devuser/work\nToken: {ghp}\nKey: {aws}\nSupport: support@example.com\n"
        )),
    );

    let before = snapshot(&root);

    // 1. Dirty scan -> exit 1, redacted paths and redacted secret snippets.
    let dirty_json_1 = privacy_cmd(&root, &["--format", "json"]);
    assert_eq!(dirty_json_1.code, 1, "{}", dirty_json_1.stderr);
    assert!(!dirty_json_1.stdout.contains("deploy.md"));
    assert!(!dirty_json_1.stdout.contains(&ghp));
    assert!(!dirty_json_1.stdout.contains(&aws));
    assert!(!dirty_json_1.stdout.contains("devuser"));
    assert!(!dirty_json_1.stdout.contains("support@example.com"));

    let parsed: serde_json::Value = serde_json::from_str(&dirty_json_1.stdout).unwrap();
    assert_eq!(parsed["schema"], "lore-privacy/v1");
    assert_eq!(parsed["summary"]["files"], 2);
    assert_eq!(parsed["summary"]["findings"], 7);

    // 2. Repeat run is byte-identical and read-only.
    let dirty_json_2 = privacy_cmd(&root, &["--format", "json"]);
    assert_eq!(dirty_json_2.code, 1);
    assert_eq!(dirty_json_2.stdout_bytes, dirty_json_1.stdout_bytes);
    assert_eq!(snapshot(&root), before);

    let dirty_text = privacy_cmd(&root, &["--reveal-paths"]);
    assert_eq!(dirty_text.code, 1);
    assert!(dirty_text.stdout.contains("deploy.md:"));
    assert!(!dirty_text.stdout.contains(&ghp));

    // 3. Remediate leaks and allowlist the documented support address.
    write(
        &root,
        "lore.json",
        r#"{
  "types": [{"name": "doc", "include": ["**/*.md"], "max_age_days": 365}],
  "privacy": {
    "allow_emails": ["support@example.com"]
  }
}"#,
    );
    write(
        &root,
        "deploy.md",
        doc(
            "# Deploy\n\nHost: `<tailscale-host>` (`192.0.2.10`)\nPath: `/Users/<name>/work`\nToken: `$GITHUB_TOKEN`\nKey: `$AWS_ACCESS_KEY_ID`\nSupport: support@example.com\n",
        ),
    );

    // 4. Rescan -> clean exit 0.
    let clean_json = privacy_cmd(&root, &["--format", "json"]);
    assert_eq!(
        clean_json.code, 0,
        "{}{}",
        clean_json.stdout, clean_json.stderr
    );
    let clean_parsed: serde_json::Value = serde_json::from_str(&clean_json.stdout).unwrap();
    assert_eq!(clean_parsed["summary"]["files"], 2);
    assert_eq!(clean_parsed["summary"]["findings"], 0);

    let clean_text = privacy_cmd(&root, &[]);
    assert_eq!(clean_text.code, 0);
    assert!(clean_text
        .stdout
        .starts_with("lore privacy: 0 findings in 2 files\n"));
}

#[test]
fn privacy_on_two_thousand_clean_documents_is_deterministic_and_fast() {
    let root = TempDir::new("privacy-bench");
    write(
        &root,
        "lore.json",
        r#"{"types": [{"name": "doc", "include": ["**/*.md"], "max_age_days": 365}]}"#,
    );
    const DOCS: usize = 2_000;
    const AREAS: usize = 20;
    let mut readme = String::from("# Bench\n\n");
    for area in 0..AREAS {
        let _ = writeln!(readme, "- area {area}");
    }
    write(&root, "README.md", doc(&readme));
    for i in 0..DOCS {
        let path = format!("area-{:02}/doc-{i:04}.md", i % AREAS);
        let text = format!(
            "# Document {i}\n\nPublic documentation endpoint https://docs.example.org/v1/doc-{i} using 192.0.2.{}.\n",
            i % 200
        );
        write(&root, &path, doc(&text));
    }

    let warm = privacy_cmd(&root, &["--format", "json"]);
    assert_eq!(warm.code, 0, "{}{}", warm.stdout, warm.stderr);

    let started = Instant::now();
    let timed = privacy_cmd(&root, &["--format", "json"]);
    let elapsed = started.elapsed();
    assert_eq!(timed.code, 0);
    assert_eq!(timed.stdout_bytes, warm.stdout_bytes);
    assert!(
        elapsed < Duration::from_secs(2),
        "warm privacy scan on {} docs took {elapsed:?}",
        DOCS + 1
    );
}

#[cfg(unix)]
#[test]
fn non_utf8_privacy_arguments_never_panic() {
    use std::os::unix::ffi::OsStringExt;

    let root = clean_tree("privacy-non-utf8");
    let os = |b: &[u8]| OsString::from_vec(b.to_vec());

    for args in [
        vec![
            os(b"privacy"),
            root.to_path_buf().into(),
            os(b"--format"),
            os(b"js\xffon"),
        ],
        vec![
            os(b"privacy"),
            root.to_path_buf().into(),
            os(b"--allow-email"),
            os(b"*@\xff.com"),
        ],
        vec![
            os(b"privacy"),
            root.to_path_buf().into(),
            os(b"--allow-private-ip"),
            os(b"10.0.\xff.1"),
        ],
        vec![os(b"privacy"), root.to_path_buf().into(), os(b"--\xffflag")],
    ] {
        let out = lore(&args);
        assert_eq!(out.code, 2, "{args:?}: {}", out.stderr);
        assert!(!out.stderr.contains("panicked"), "{args:?}: {}", out.stderr);
        assert!(
            out.stderr.contains("usage: lore privacy"),
            "{args:?}: {}",
            out.stderr
        );
    }
}
