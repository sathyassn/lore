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
    write(&root, "lore.yaml", CONFIG);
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
        vec!["privacy", r, "--hide-paths=yes"],
        // Names are shown without it, so the old option is refused.
        vec!["privacy", r, "--reveal-paths"],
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

    // Malformed lore.yaml in the tree is exit 2.
    let bad_cfg = TempDir::new("privacy-malformed-config");
    write(
        &bad_cfg,
        "lore.yaml",
        "types: {doc: {}}\nprivacy: {bad: []}\n",
    );
    write(&bad_cfg, "README.md", "# Hi\n");
    let out = privacy_cmd(&bad_cfg, &[]);
    assert_eq!(out.code, 2);
    let named = "\"bad\" is not a known key";
    assert!(out.stderr.contains(named), "{}", out.stderr);
}

#[test]
fn errors_hide_paths_when_asked() {
    let base = TempDir::new("privacy-error-paths");
    write(&base, "client-folder/file.md", "# File\n");
    write(&base, "client-folder/bad.json", "{ nope");
    write(&base, "client-folder/binary.json", [0xff, 0xfe]);
    write(&base, "bad-tree/client-folder/lore.yaml", "[]");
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
        let shown = lore(&args);
        assert_eq!(shown.code, 2, "{args:?}");
        assert!(
            shown.stderr.contains("client-folder"),
            "{args:?}: {}",
            shown.stderr
        );

        args.push("--hide-paths");
        let hidden = lore(&args);
        assert_eq!(hidden.code, 2, "{args:?}: {}", hidden.stderr);
        assert!(
            !hidden.stderr.contains("client-folder"),
            "{args:?}: {}",
            hidden.stderr
        );
        assert!(hidden.stderr.contains("path#"), "{}", hidden.stderr);
    }

    // A mistyped option is named without its value.
    let out = lore(["privacy", &format!("--confg={tree}/lore.yaml")]);
    assert_eq!(out.code, 2);
    assert!(out.stderr.contains("`--confg`"), "{}", out.stderr);
    assert!(!out.stderr.contains("client-folder"), "{}", out.stderr);
}

#[test]
fn errors_hide_bad_values_when_asked() {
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
    let configs = [
        "without_labels: ['[client-folder']",
        "exclude: ['client-folder//x']",
        "entry_points: ['client-folder/{a']",
        "/srv/client-folder: 1",
        "privacy: {allow_paths: ['[client-folder']}",
        "privacy: {allow_emails: [client-folder/a]}",
        "privacy: {allow_private_ips: [client-folder/8]}",
        "always_optional: [a/client-folder]",
    ];
    let folder = TempDir::new("privacy-error-values-config");
    for (n, text) in configs.iter().enumerate() {
        write(
            &folder,
            &format!("{n}.yaml"),
            format!("types: {{doc: {{}}}}\n{text}\n"),
        );
        let path = folder.join(format!("{n}.yaml"));
        cases.push(vec![format!("--config={}", path.to_str().unwrap())]);
    }

    let mut wrong = Vec::new();
    for case in &cases {
        let mut args = vec!["privacy", tree];
        args.extend(case.iter().map(String::as_str));
        let shown = lore(&args);
        args.push("--hide-paths");
        let hidden = lore(&args);
        let right = hidden.code == 2
            && hidden.stderr.contains("path#")
            && !hidden.stderr.contains("client-folder")
            && shown.code == 2
            && shown.stderr.contains("client-folder");
        if !right {
            let first = |text: &str| text.lines().next().unwrap_or_default().to_string();
            wrong.push((first(&hidden.stderr), first(&shown.stderr)));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn hide_paths_as_the_value_of_an_option_is_not_the_option() {
    let bad = "--format=/srv/client-folder";
    let mut wrong = Vec::new();
    for option in [
        "--format",
        "--config",
        "--allow-email",
        "--allow-private-ip",
    ] {
        let shown = lore(["privacy", bad, option, "--hide-paths"]);
        let hidden = lore(["privacy", bad, option, "x", "--hide-paths"]);
        if hidden.stderr.contains("client-folder") || !shown.stderr.contains("client-folder") {
            wrong.push(option);
        }
    }
    assert!(wrong.is_empty(), "{wrong:?}");
}

#[test]
fn detects_all_categories_and_never_echoes_raw_secrets() {
    let root = TempDir::new("privacy-all-categories");
    write(&root, "lore.yaml", CONFIG);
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

    let text_redacted = privacy_cmd(&root, &["--hide-paths"]);
    let text_revealed = privacy_cmd(&root, &[]);
    let json_redacted = privacy_cmd(&root, &["--format", "json", "--hide-paths"]);
    let json_revealed = privacy_cmd(&root, &["--format", "json"]);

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

    // File names are shown, unless --hide-paths hides them.
    assert!(!text_redacted.stdout.contains("notes/leaks.md"));
    assert!(!json_redacted.stdout.contains("notes/leaks.md"));
    assert!(text_revealed.stdout.contains("notes/leaks.md"));
    assert!(json_revealed.stdout.contains("notes/leaks.md"));

    // NEVER echo raw secrets, usernames, Tailscale hostnames, IP host octets or emails,
    // whether paths are shown or not!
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

    // Verify canonical lore-privacy/v2 JSON structure and counts.
    let parsed: serde_json::Value = serde_json::from_str(&json_revealed.stdout).unwrap();
    let mut canonical = serde_json::to_string_pretty(&parsed).unwrap();
    canonical.push('\n');
    assert_eq!(json_revealed.stdout, canonical);

    assert_eq!(parsed["schema"], "lore-privacy/v2");
    assert_eq!(parsed["paths"], "shown");
    assert_eq!(parsed["summary"]["documents"], 1);
    assert_eq!(parsed["summary"]["findings"], 16);
    assert_eq!(parsed["summary"]["not_read"], 0);
    assert_eq!(parsed["summary"]["by_category"]["network"], 5);
    assert_eq!(parsed["summary"]["by_category"]["path"], 3);
    assert_eq!(parsed["summary"]["by_category"]["secret"], 7);
    assert_eq!(parsed["summary"]["by_category"]["email"], 1);

    // Deterministic across runs.
    let second = privacy_cmd(&root, &["--format", "json"]);
    assert_eq!(second.stdout_bytes, json_revealed.stdout_bytes);
}

#[test]
fn allowlists_in_cli_and_config_suppress_expected_matches() {
    let root = TempDir::new("privacy-allowlists");
    write(
        &root,
        "lore.yaml",
        format!(
            "{CONFIG}exclude: ['excluded/**']\nprivacy:\n  allow_emails: ['*@acme-docs.test']\n  \
             allow_private_ips: [10.0.0.0/24]\n  allow_paths: ['fixtures/**']\n"
        ),
    );
    write(
        &root,
        "README.md",
        doc(
            "# Networking\n\nAllowed email: docs@acme-docs.test\nCLI-allowed email: ops@acme.test\nAllowed CIDR IP: 10.0.0.42\nCLI-allowed IP: 192.168.9.5\n",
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
    let partial = privacy_cmd(&root, &["--format", "json"]);
    assert_eq!(partial.code, 1, "{}", partial.stderr);
    let parsed: serde_json::Value = serde_json::from_str(&partial.stdout).unwrap();
    assert_eq!(parsed["summary"]["documents"], 1);
    assert_eq!(parsed["summary"]["allowed_by_settings"], 2);
    assert_eq!(
        parsed["summary"]["left_out"],
        serde_json::json!({"not_markdown": 0, "symbolic_links": 0, "allow_paths": 1, "exclude": 1})
    );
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

    // A lore.yaml with a `privacy` block remains compatible with `lore check` and `lore index`.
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
    // fixtures/synthetic.md is an orphan: the index counts it, and all was read.
    assert_eq!(index_out.code, 0, "{}", index_out.stderr);
}

#[test]
fn works_with_and_without_settings_and_respects_scope() {
    // Tree with NO lore.yaml scans .md and .markdown files, skips .txt and .git.
    let root = TempDir::new("privacy-no-config");
    write(&root, "README.md", "# Clean\n\nNo leaks here.\n");
    write(&root, "notes/info.markdown", "Contact leak@corp.test\n");
    write(&root, "notes/ignored.txt", "Ignored /Users/alice/secret\n");
    write(&root, ".git/notes.md", "Git internal /Users/alice/secret\n");

    let out = privacy_cmd(&root, &["--format", "json"]);
    assert_eq!(out.code, 1, "{}", out.stderr);
    let parsed: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    assert_eq!(parsed["summary"]["documents"], 2);
    assert_eq!(parsed["summary"]["findings"], 1);
    assert_eq!(parsed["findings"][0]["path"], "notes/info.markdown");
    assert_eq!(parsed["findings"][0]["code"], "email-address");

    // Default PATH is current working directory.
    let cwd_clean = clean_tree("privacy-cwd");
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_lore"));
    cmd.args(["privacy", "--format", "json"])
        .current_dir(&cwd_clean);
    let cwd_out = common::run_lore(&mut cmd);
    assert_eq!(
        cwd_out.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&cwd_out.stderr)
    );
    let cwd_json: serde_json::Value = serde_json::from_slice(&cwd_out.stdout).unwrap();
    assert_eq!(cwd_json["schema"], "lore-privacy/v2");
    assert_eq!(cwd_json["summary"]["documents"], 1);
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
        "lore.yaml",
        "types: {doc: {}}\nmax_file_bytes: 128\n",
    );
    // Clean document with UTF-8 BOM and CRLF endings.
    write(&root, "README.md", "\u{feff}# Clean\r\n\r\nSafe text.\r\n");
    // Symlink pointing outside the tree -> must NEVER be followed or read.
    symlink(outside.join("external.md"), root.join("linked-secret.md")).unwrap();
    // Directory symlink loop -> must NEVER hang.
    symlink(&root, root.join("loop-dir")).unwrap();
    // Oversized file -> reported as file-too-large and never scanned.
    write(&root, "big.md", format!("{}\n{ghp}\n", "a".repeat(200)));
    // Non-UTF-8 file -> reported as not-utf8.
    write(&root, "bad.md", b"# Bad\n\xff\xfe\n");

    let before = snapshot(&root);
    let out = privacy_cmd(&root, &["--format", "json"]);
    assert_eq!(out.code, 2, "{}", out.stderr);
    assert_eq!(snapshot(&root), before);

    let parsed: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
    // Only README.md is read; the links are counted and not followed.
    assert_eq!(parsed["summary"]["documents"], 1);
    assert_eq!(parsed["summary"]["left_out"]["symbolic_links"], 2);
    assert_eq!(parsed["summary"]["findings"], 0);
    assert_eq!(parsed["summary"]["not_read"], 2);
    assert_eq!(parsed["not_read"][0]["path"], "bad.md");
    assert_eq!(parsed["not_read"][0]["code"], "not-utf8");
    assert_eq!(parsed["not_read"][1]["path"], "big.md");
    assert_eq!(parsed["not_read"][1]["code"], "file-too-large");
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
    write(
        &outside,
        "off.yaml",
        "types: {doc: {}}\nprivacy: {allow_paths: ['**']}\n",
    );
    symlink(outside.join("off.yaml"), tree.join("lore.yaml")).unwrap();
    let out = privacy_cmd(&tree, &[]);
    assert_eq!(out.code, 2, "{}{}", out.stdout, out.stderr);
    assert!(out.stderr.contains("symbolic link"), "{}", out.stderr);
    // Naming that config is a choice, so it is used.
    let named = outside.join("off.yaml");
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
    write(&root, "lore.yaml", CONFIG);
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
            "# Deploy\n\nHost: node.tail0test.ts.net (100.64.5.10 / 192.168.1.20)\nPath: /Users/devuser/work\nToken: {ghp}\nKey: {aws}\nSupport: support@corp.test\n"
        )),
    );

    let before = snapshot(&root);

    // 1. Dirty scan -> exit 1, redacted paths and redacted secret snippets.
    let dirty_json_1 = privacy_cmd(&root, &["--format", "json", "--hide-paths"]);
    assert_eq!(dirty_json_1.code, 1, "{}", dirty_json_1.stderr);
    assert!(!dirty_json_1.stdout.contains("deploy.md"));
    assert!(!dirty_json_1.stdout.contains(&ghp));
    assert!(!dirty_json_1.stdout.contains(&aws));
    assert!(!dirty_json_1.stdout.contains("devuser"));
    assert!(!dirty_json_1.stdout.contains("support@corp.test"));

    let parsed: serde_json::Value = serde_json::from_str(&dirty_json_1.stdout).unwrap();
    assert_eq!(parsed["schema"], "lore-privacy/v2");
    assert_eq!(parsed["summary"]["documents"], 2);
    assert_eq!(parsed["summary"]["findings"], 7);

    // 2. Repeat run is byte-identical and read-only.
    let dirty_json_2 = privacy_cmd(&root, &["--format", "json", "--hide-paths"]);
    assert_eq!(dirty_json_2.code, 1);
    assert_eq!(dirty_json_2.stdout_bytes, dirty_json_1.stdout_bytes);
    assert_eq!(snapshot(&root), before);

    let dirty_text = privacy_cmd(&root, &[]);
    assert_eq!(dirty_text.code, 1);
    assert!(dirty_text.stdout.contains("deploy.md:"));
    assert!(!dirty_text.stdout.contains(&ghp));

    // 3. Remediate leaks and allowlist the documented support address.
    write(
        &root,
        "lore.yaml",
        format!("{CONFIG}privacy: {{allow_emails: [support@corp.test]}}\n"),
    );
    write(
        &root,
        "deploy.md",
        doc(
            "# Deploy\n\nHost: `<tailscale-host>` (`192.0.2.10`)\nPath: `/Users/<name>/work`\nToken: `$GITHUB_TOKEN`\nKey: `$AWS_ACCESS_KEY_ID`\nSupport: support@corp.test\n",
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
    assert_eq!(clean_parsed["summary"]["documents"], 2);
    assert_eq!(clean_parsed["summary"]["findings"], 0);

    let clean_text = privacy_cmd(&root, &[]);
    assert_eq!(clean_text.code, 0);
    assert!(clean_text
        .stdout
        .starts_with("2 documents read, 0 findings. "));
}

// The cases by their numbers in the list of cases.

/// The line that says what was not searched.
const GIT: &str =
    "Only the files as they are now were read. Older versions in Git were not searched.";

/// Asserts that a run ends with `code` and prints exactly `expected`.
fn assert_prints(root: &Path, args: &[&str], code: i32, expected: &[&str]) {
    let out = privacy_cmd(root, args);
    let lines: Vec<&str> = out.stdout.lines().collect();
    assert_eq!(lines, expected, "{args:?}");
    assert_eq!((out.code, out.stderr.as_str()), (code, ""), "{args:?}");
}

/// The lines of `lore check` or `lore privacy` that stop.
fn stops(stdout: &str) -> Vec<String> {
    let lines = stdout.lines().filter(|line| line.starts_with("stops "));
    let mut lines: Vec<String> = lines.map(str::to_string).collect();
    lines.sort();
    lines
}

#[test]
fn privacy_1_and_5_nothing_found_says_what_was_not_read() {
    let root = clean_tree("privacy-1");
    let nothing = "1 document read, 0 findings. Not read: 0 files that are not Markdown.";
    assert_prints(&root, &[], 0, &[nothing, GIT]);
    write(&root, "a.pdf", "x");
    let one = "1 document read, 0 findings. Not read: 1 file that is not Markdown.";
    assert_prints(&root, &[], 0, &[one, GIT]);
    for name in ["papers/b.pdf", "papers/c.JPG", "d.txt"] {
        write(&root, name, "mail jo@corp.test");
    }
    let more = "1 document read, 0 findings. Not read: 4 files that are not Markdown.";
    assert_prints(&root, &[], 0, &[more, GIT]);
}

#[test]
fn privacy_2_3_and_8_a_finding_names_file_line_and_kind() {
    let root = clean_tree("privacy-2");
    let (ghp, ..) = synthetic_secrets();
    write(&root, "guides/deploy.md", format!("# Deploy\n\n{ghp}\n"));
    write(
        &root,
        "guides/setup.md",
        "Path /home/jotest/x\nask jo@corp.test\non 10.1.2.3\n",
    );
    assert_prints(
        &root,
        &[],
        1,
        &[
            "3 documents read, 4 findings. Not read: 0 files that are not Markdown.",
            GIT,
            "stops   guides/deploy.md:3: secret (github-token), value hidden. Remove it, or allow \
             it under privacy in lore.yaml.",
            "stops   guides/setup.md:1: path (linux-home-path). Remove it, or allow it under \
             privacy in lore.yaml.",
            "stops   guides/setup.md:2: email (email-address). Remove it, or allow it under \
             privacy in lore.yaml.",
            "stops   guides/setup.md:3: network (rfc1918-ip). Remove it, or allow it under \
             privacy in lore.yaml.",
        ],
    );
}

/// The next step names the file that this call reads, and without settings it
/// says that somebody has to make it.
#[test]
fn privacy_2_the_next_step_names_the_settings_in_use() {
    let root = TempDir::new("privacy-2-settings");
    write(&root, "My Docs/a.md", "on 10.1.2.3\n");
    write(&root, "scan.yaml", "types: {note: {}}\n");
    // Relative names: Lore hides the user name in the path of a home folder,
    // and the scratch folder may lie in one.
    let (docs, scan) = ("My Docs", "scan.yaml");
    let lore = |args: &[&str]| {
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_lore"));
        cmd.args(args).current_dir(&root);
        let out = common::run_lore(&mut cmd);
        common::Output {
            code: out.status.code().unwrap(),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stdout_bytes: out.stdout,
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        }
    };
    let found = "a.md:1: network (rfc1918-ip). Remove it, or";
    let by_config = format!("stops   {found} allow it under privacy in {scan}.");
    let out = lore(&["privacy", docs, "--config", scan]);
    assert_eq!((out.code, stops(&out.stdout)), (1, vec![by_config.clone()]));
    // lore check reads the same file.
    let out = lore(&["check", docs, "--config", scan]);
    assert_eq!((out.code, stops(&out.stdout)), (1, vec![by_config]));
    let out = lore(&["privacy", docs]);
    let without = "create lore.yaml with at least one type in the searched folder and add the \
                   exception there under privacy.";
    assert_eq!(stops(&out.stdout), [format!("stops   {found} {without}")]);
    let json = lore(&["privacy", docs, "--format", "json"]).stdout;
    assert!(json.contains(without), "{json}");
    // The named step works in each case.
    let allow = "types: {note: {}}\nprivacy: {allow: [{file: a.md, kind: rfc1918-ip}]}\n";
    write(&root, "scan.yaml", allow);
    let out = lore(&["privacy", docs, "--config", scan]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    let said = format!("0 found, 1 allowed by {scan}\n");
    assert!(out.stdout.contains(&said), "{}", out.stdout);
    write(&root, "My Docs/lore.yaml", allow);
    assert_eq!(lore(&["privacy", docs]).code, 0);
    write(&root, "scan.yaml", "types: {note: {}}\nmax_file_bytes: 5\n");
    let out = lore(&["privacy", docs, "--config", scan]);
    let raise = format!("Raise max_file_bytes in {scan}.");
    assert!(out.stdout.contains(&raise), "{}", out.stdout);
}

#[test]
fn privacy_3_the_personal_sets_do_not_look_for_addresses_and_home_paths() {
    let sets = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sets");
    for (set, is_personal) in [
        ("personal-affairs", true),
        ("personal-project", true),
        ("technical-project", false),
    ] {
        let root = TempDir::new(&format!("privacy-3-{set}"));
        fs::copy(sets.join(set).join("lore.yaml"), root.join("lore.yaml")).unwrap();
        write(
            &root,
            "a.md",
            "ask jo@corp.test, see /Users/jotest/a\non 10.1.2.3\n",
        );
        let out = privacy_cmd(&root, &[]);
        assert_eq!(out.code, 1, "{set}: {}{}", out.stdout, out.stderr);
        let network = "stops   a.md:2: network (rfc1918-ip). Remove it, or allow it under \
                       privacy in lore.yaml."
            .to_string();
        let off = "Not searched for, switched off in lore.yaml: email-address, linux-home-path, \
                   macos-home-path, windows-home-path\n";
        if is_personal {
            assert_eq!(stops(&out.stdout), [network], "{set}");
            assert!(out.stdout.contains(off), "{set}: {}", out.stdout);
        } else {
            assert_eq!(stops(&out.stdout).len(), 3, "{set}: {}", out.stdout);
            assert!(!out.stdout.contains("switched off"), "{set}");
        }
    }
}

#[test]
fn privacy_4_one_line_allows_one_kind_in_one_file() {
    let root = clean_tree("privacy-4");
    let (ghp, ..) = synthetic_secrets();
    let text = format!("ask jo@corp.test\non 10.1.2.3\n{ghp}\n");
    write(&root, "guides/setup.md", &text);
    write(&root, "guides/other.md", "ask jo@corp.test\n");
    let allow = "{file: guides/setup.md, kind: email-address}";
    let token = "{file: guides/setup.md, kind: github-token}";
    let settings = format!("{CONFIG}privacy: {{allow: [{allow}, {token}]}}\n");
    write(&root, "lore.yaml", settings);
    assert_prints(
        &root,
        &[],
        1,
        &[
            "3 documents read, 2 findings. Not read: 0 files that are not Markdown.",
            GIT,
            "2 found, 2 allowed by lore.yaml",
            "stops   guides/other.md:1: email (email-address). Remove it, or allow it under \
             privacy in lore.yaml.",
            "stops   guides/setup.md:2: network (rfc1918-ip). Remove it, or allow it under \
             privacy in lore.yaml.",
        ],
    );
}

#[test]
fn privacy_6_a_file_that_cannot_be_searched_is_named() {
    let root = TempDir::new("privacy-6");
    write(
        &root,
        "lore.yaml",
        "types: {doc: {}}\nmax_file_bytes: 100\n",
    );
    write(&root, "a.md", "ask jo@corp.test\n");
    write(&root, "big.md", "x".repeat(101));
    write(&root, "notes/old-letter.md", b"\xff ask jo@corp.test\n");
    assert_prints(
        &root,
        &[],
        2,
        &[
            "1 document read, 1 finding. Not read: 0 files that are not Markdown.",
            GIT,
            "unread  big.md: larger than 100 bytes, not searched. Raise max_file_bytes in \
             lore.yaml.",
            "unread  notes/old-letter.md: not UTF-8, not searched.",
            "stops   a.md:1: email (email-address). Remove it, or allow it under privacy in \
             lore.yaml.",
        ],
    );
}

#[test]
fn privacy_9_without_settings_every_document_is_read() {
    let root = TempDir::new("privacy-9");
    write(&root, "a.md", "# A\n");
    write(&root, "b/c.markdown", "# C\n");
    let line = "2 documents read (no lore.yaml), 0 findings. Not read: 0 files that are not \
                Markdown.";
    assert_prints(&root, &[], 0, &[line, GIT]);
}

#[test]
fn privacy_10_the_three_older_settings_stay() {
    let root = TempDir::new("privacy-10");
    let privacy = "privacy: {allow_emails: ['*@acme-docs.test'], allow_private_ips: [10.0.0.0/8], \
                   allow_paths: ['samples/**']}\nexclude: ['old/**']\n";
    write(&root, "lore.yaml", format!("{CONFIG}{privacy}"));
    write(&root, "a.md", "ask docs@acme-docs.test on 10.1.2.3\n");
    write(&root, "samples/b.md", "ask jo@corp.test\n");
    write(&root, "old/c.md", "ask jo@corp.test\n");
    let left_out = "Not read: 0 files that are not Markdown, 1 document left out by allow_paths, \
                    1 document left out by exclude.";
    assert_prints(
        &root,
        &[],
        0,
        &[
            &format!("1 document read, 0 findings. {left_out}"),
            GIT,
            "0 found, 2 allowed by lore.yaml",
        ],
    );
    write(&root, "d.md", "ask jo@corp.test\n");
    assert_prints(
        &root,
        &["--allow-email", "jo@corp.test"],
        0,
        &[
            &format!("2 documents read, 0 findings. {left_out}"),
            GIT,
            "0 found, 2 allowed by lore.yaml, 1 allowed by the options of this call",
        ],
    );
}

#[test]
fn privacy_11_a_private_value_in_a_name_is_found_and_hidden() {
    let root = clean_tree("privacy-11");
    write(&root, "guides/jo.test@corp.test.md", doc("# A\n"));
    write(&root, "server-10.1.2.3/b.md", doc("# B\n"));
    assert_prints(
        &root,
        &[],
        1,
        &[
            "3 documents read, 2 findings. Not read: 0 files that are not Markdown.",
            GIT,
            "stops   guides/[hidden].md:1: private data in the file name (email-address). Rename \
             it, or allow it under privacy in lore.yaml.",
            "stops   [hidden]/b.md:1: private data in the folder name (rfc1918-ip). Rename it, \
             or allow it under privacy in lore.yaml.",
        ],
    );
    // One line allows a name too.
    let allow = "privacy: {allow: [{file: 'server-*/**', kind: rfc1918-ip}]}\n";
    write(&root, "lore.yaml", format!("{CONFIG}{allow}"));
    let out = privacy_cmd(&root, &[]);
    assert_eq!(stops(&out.stdout).len(), 1, "{}", out.stdout);
    assert!(out.stdout.contains("1 found, 1 allowed by lore.yaml"));
}

/// A name with a private value stands in no output of either command, also
/// where the document has other faults or is the target of a broken link.
#[test]
fn privacy_11_no_output_holds_a_private_value_of_a_name() {
    let root = clean_tree("privacy-11-check");
    write(&root, "guides/jo.test@corp.test.md", "# No labels\n");
    write(&root, "host-10.1.2.3/b.md", b"\xff");
    write(
        &root,
        "guides/links.md",
        doc("# Links\n\n[a](gone.test@corp.test.md)\n[[gone.wiki@corp.test]]\n"),
    );
    for command in ["check", "privacy"] {
        for extra in [
            &[][..],
            &["--hide-paths"],
            &["--format", "json"],
            &["--format", "json", "--hide-paths"],
        ] {
            let mut args: Vec<OsString> = vec![command.into(), root.as_os_str().into()];
            args.extend(extra.iter().map(Into::into));
            let out = lore(args);
            assert_eq!(out.code, 2, "{command} {extra:?}: {}", out.stderr);
            let said = format!("{}{}", out.stdout, out.stderr);
            for part in ["corp.test", "jo.test", "gone.", "10.1.2.3"] {
                assert!(!said.contains(part), "{command} {extra:?}: {part}\n{said}");
            }
            let mark = if extra.contains(&"--hide-paths") {
                "path#"
            } else {
                "guides/[hidden].md"
            };
            assert!(said.contains(mark), "{command} {extra:?}: {said}");
        }
    }
}

#[test]
fn check_4_and_privacy_7_private_data_stops_whatever_is_enforced() {
    let root = TempDir::new("privacy-7");
    write(&root, "lore.yaml", format!("{CONFIG}enforce: list\n"));
    write(&root, "docs/README.md", "# Home\n\n[gone](gone.md)\n");
    write(
        &root,
        "docs/plan/servers.md",
        doc("# Servers\n\non 10.1.2.3\n"),
    );
    let out = common::check(&root, &[]);
    assert_eq!(out.code, 1, "{}{}", out.stdout, out.stderr);
    let line = "stops   docs/plan/servers.md:13: network (rfc1918-ip). Remove it, or allow it \
                under privacy in lore.yaml.";
    assert_eq!(stops(&out.stdout), [line]);
    assert!(out.stdout.contains(" 1 stop, "), "{}", out.stdout);
    let other = "would stop  docs/README.md:3: ";
    assert!(out.stdout.contains(other), "{}", out.stdout);

    // Without the private data the same folder passes.
    write(&root, "docs/plan/servers.md", doc("# Servers\n"));
    assert_eq!(common::check(&root, &[]).code, 0);
}

#[test]
fn check_stops_on_a_mailto_address_that_is_not_allowed() {
    let root = clean_tree("privacy-mailto");
    let allow = "privacy: {allow_emails: [docs@corp.test]}\n";
    write(
        &root,
        "lore.yaml",
        format!("{CONFIG}enforce: list\n{allow}"),
    );
    let page = |address: &str| write(&root, "a.md", doc(&format!("[mail](mailto:{address})\n")));
    page("docs@corp.test");
    let out = common::check(&root, &[]);
    assert_eq!((out.code, stops(&out.stdout)), (0, vec![]));
    page("other@corp.test");
    let out = common::check(&root, &[]);
    let line = "stops   a.md:11: email (email-address). Remove it, or allow it under privacy in \
                lore.yaml."
        .to_string();
    assert_eq!((out.code, stops(&out.stdout)), (1, vec![line]));
}

/// The Git hook passes names in; private data stops there too, in the content
/// and in a folder name, and only for the files that it names.
#[test]
fn check_changed_stops_on_private_data_in_the_named_files() {
    let root = clean_tree("privacy-changed");
    write(&root, "lore.yaml", format!("{CONFIG}enforce: list\n"));
    write(&root, "a.md", doc("on 10.1.2.3\n"));
    write(&root, "b.md", doc("ask jo@corp.test\n"));
    write(&root, "jo@corp.test/c.md", doc("# C\n"));
    let changed = |names: &[&str]| {
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_lore"));
        cmd.args(["check", "--as-of", common::AS_OF, "--changed"])
            .args(names)
            .current_dir(&root);
        let out = common::run_lore(&mut cmd);
        let text = String::from_utf8(out.stdout).unwrap();
        (out.status.code(), stops(&text))
    };
    let a = "stops   a.md:11: network (rfc1918-ip). Remove it, or allow it under privacy in \
             lore.yaml."
        .to_string();
    let c = "stops   [hidden]/c.md:1: private data in the folder name (email-address). Rename \
             it, or allow it under privacy in lore.yaml."
        .to_string();
    assert_eq!(changed(&["README.md"]), (Some(0), vec![]));
    assert_eq!(changed(&["a.md"]), (Some(1), vec![a]));
    assert_eq!(changed(&["jo@corp.test/c.md"]), (Some(1), vec![c]));
}

/// Both commands find the same on the same folder.
#[test]
fn check_and_privacy_never_disagree() {
    let root = TempDir::new("privacy-both");
    let (ghp, _, _, _, _, aws, _) = synthetic_secrets();
    let privacy = "exclude: ['old/**']\nprivacy:\n  off: [macos-home-path]\n  \
                   allow_emails: ['*@example.com']\n  allow_paths: ['samples/**']\n  \
                   allow: [{file: a.md, kind: rfc1918-ip}]\n";
    write(&root, "lore.yaml", format!("{CONFIG}{privacy}"));
    let text = format!(
        "docs@example.com jo@corp.test 10.1.2.3 100.64.1.2\n/Users/jotest/a /home/jotest/b\n\
         {ghp} {aws}\nbox.tail0test.ts.net\n"
    );
    for path in [
        "a.md",
        "b/c.markdown",
        "old/d.md",
        "samples/e.md",
        "jo@corp.test/f.md",
    ] {
        write(&root, path, doc(&text));
    }
    write(&root, "labels.md", "---\nowner: jo@corp.test\n---\n");
    write(&root, "broken.md", "---\nowner: jo@corp.test\n");
    write(&root, "not-text.md", b"\xff");

    let findings = |command: &str| {
        let args = [
            command.as_ref(),
            root.as_os_str(),
            "--format".as_ref(),
            "json".as_ref(),
        ];
        let out = lore(args);
        assert_eq!(out.code, 2, "{command}: {}", out.stderr);
        let json: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
        let all = json["findings"].as_array().unwrap().iter();
        let mut found: Vec<String> = all
            .filter(|f| command == "privacy" || f["check"] == "privacy")
            .map(|f| format!("{} {} {} {}", f["path"], f["line"], f["code"], f["message"]))
            .collect();
        found.sort();
        found
    };
    let found = findings("privacy");
    assert!(found.len() > 20, "{found:#?}");
    assert_eq!(findings("check"), found);

    let privacy = privacy_cmd(&root, &[]).stdout;
    let check = stops(&common::check(&root, &[]).stdout);
    for line in stops(&privacy) {
        assert!(check.contains(&line), "{line}\n{check:#?}");
    }
}

/// What `lore check` prints without private data holds no word of it, so that
/// it is the same as before the search was added.
#[test]
fn check_says_nothing_about_private_data_where_there_is_none() {
    let root = clean_tree("privacy-none");
    write(&root, "home/garden/a.md", doc("# A\n\n[gone](gone.md)\n"));
    for args in [&[][..], &["--format", "json"]] {
        let out = common::check(&root, args);
        assert_eq!(out.code, 1, "{}", out.stderr);
        assert!(out.stdout.contains("home/garden/a.md"), "{}", out.stdout);
        let said = out.stdout.to_lowercase();
        assert!(!said.contains("priva"), "{said}");
    }
}

/// The standard error of `lore check` in `folder`, which must end with 2.
fn wrong_check(folder: &Path, args: &[&str]) -> String {
    let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_lore"));
    cmd.arg("check").args(args).current_dir(folder);
    let out = common::run_lore(&mut cmd);
    let said = String::from_utf8(out.stderr).unwrap();
    assert_eq!(out.status.code(), Some(2), "{args:?}: {said}");
    said
}

#[test]
fn check_errors_never_show_a_private_value() {
    let base = TempDir::new("check-error-values");
    write(&base, "tree/lore.yaml", CONFIG);
    write(&base, "tree/a.txt", "x");
    write(&base, "tree/jo@corp.test.txt", "x");
    let private = "types: {doc: {}}\nexclude: ['[jo@corp.test']\n";
    write(&base, "tree/bad.yaml", private);
    write(&base, "bad/lore.yaml", private);
    write(&base, "none-jo@corp.test/a.md", "# A\n");
    write(&base, "old-jo@corp.test/lore.json", "{}");
    let tree = base.join("tree");
    let mut wrong = Vec::new();
    for args in [
        &["--as-of", "jo@corp.test"][..],
        &["--format=jo@corp.test"],
        &["--jo@corp.test"],
        &["--confg=jo@corp.test"],
        &["a.md", "jo@corp.test"],
        &["jo@corp.test"],
        &["jo@corp.test.txt"],
        &["--config", "jo@corp.test"],
        &["--config", "lore.yaml", "jo@corp.test"],
        &["--config", "lore.yaml", "jo@corp.test.txt"],
        &["--config", "bad.yaml"],
        &["../bad"],
        &["../none-jo@corp.test"],
        &["../old-jo@corp.test"],
    ] {
        for hide in [false, true] {
            let mut args = args.to_vec();
            if hide {
                args.push("--hide-paths");
            }
            let said = wrong_check(&tree, &args);
            if said.contains("corp.test") {
                wrong.push((args.join(" "), said.lines().next().unwrap().to_string()));
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn check_errors_hide_paths_when_asked() {
    let base = TempDir::new("check-error-paths");
    write(&base, "tree/lore.yaml", CONFIG);
    write(&base, "tree/client-folder.txt", "x");
    let bad = "types: {doc: {}}\nexclude: ['client-folder//x']\n";
    write(&base, "tree/bad.yaml", bad);
    write(&base, "bad/lore.yaml", bad);
    write(&base, "client-folder/a.md", "# A\n");
    write(&base, "old/client-folder/lore.json", "{}");
    let tree = base.join("tree");
    let mut wrong = Vec::new();
    for args in [
        &["--as-of", "/srv/client-folder"][..],
        &["--format", "/srv/client-folder"],
        &["-/srv/client-folder"],
        &["a.md", "client-folder/b.md"],
        &["client-folder/gone"],
        &["client-folder.txt"],
        &["--config", "client-folder.yaml"],
        &["--config", "bad.yaml"],
        &["--config", "lore.yaml", "client-folder"],
        &["--config", "lore.yaml", "client-folder.txt"],
        &["../bad"],
        &["../client-folder"],
        &["../old/client-folder"],
    ] {
        let shown = wrong_check(&tree, args);
        let hidden = wrong_check(&tree, &[args, &["--hide-paths"]].concat());
        if !shown.contains("client-folder")
            || hidden.contains("client-folder")
            || !hidden.contains("path#")
        {
            let first = |text: &str| text.lines().next().unwrap().to_string();
            wrong.push((first(&shown), first(&hidden)));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");

    // As the value of an option it does not ask to hide anything.
    let said = wrong_check(
        &tree,
        &["--config", "--hide-paths", "a.md", "client-folder"],
    );
    assert!(said.contains("client-folder"), "{said}");
}

#[cfg(unix)]
#[test]
fn check_changed_hides_a_name_that_it_cannot_open() {
    use std::os::unix::fs::PermissionsExt;

    let root = clean_tree("check-changed-locked");
    write(&root, "locked/a.md", doc("# A\n"));
    // Its name begins like an error about `x`.
    write(&root, "x: locked/a.md", doc("# A\n"));
    let allow = |mode| {
        for folder in ["locked", "x: locked"] {
            let mode = fs::Permissions::from_mode(mode);
            fs::set_permissions(root.join(folder), mode).unwrap();
        }
    };
    allow(0o000);
    let readable = root.join("locked/a.md").symlink_metadata().is_ok();
    let run = |name: &str, extra: &[&str]| {
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_lore"));
        cmd.args(["check", "--changed", "README.md", "x", name])
            .args(extra)
            .current_dir(&root);
        let out = common::run_lore(&mut cmd);
        String::from_utf8(out.stderr).unwrap()
    };
    let folders = ["locked", "x: locked"];
    let said = folders.map(|folder| {
        let name = format!("{folder}/jo@corp.test.md");
        (run(&name, &[]), run(&name, &["--hide-paths"]))
    });
    allow(0o755);
    if readable {
        // An administrator may open everything.
        return;
    }
    for (folder, (shown, hidden)) in folders.iter().zip(said) {
        let line = format!("lore: cannot open {folder}/[hidden].md: permission denied\n");
        assert_eq!(shown, line);
        let name = format!("{folder}/jo@corp.test.md");
        let line = format!(
            "lore: cannot open {}: permission denied\n",
            lore_core::report::redact(&name)
        );
        assert_eq!(hidden, line);
    }
}

/// Runs `lore` with `command` on `root` again and again while `page` is
/// exchanged for a symbolic link to `target` and back, and gives each output
/// to `look`.
#[cfg(unix)]
fn while_a_page_changes(
    root: &Path,
    command: &str,
    page: &str,
    target: &Path,
    mut look: impl FnMut(&common::Output),
) {
    use std::sync::atomic::{AtomicBool, Ordering};

    // Pages before it, so that some time passes between the walk and its turn.
    for i in 0..300 {
        write(root, &format!("a/{i:03}.md"), doc("# A\n"));
    }
    let kept = root.join("kept.txt");
    fs::copy(root.join(page), &kept).unwrap();
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let beside = root.join("beside.txt");
            while !done.load(Ordering::Relaxed) {
                fs::copy(&kept, &beside).unwrap();
                fs::rename(&beside, root.join(page)).unwrap();
                std::thread::sleep(Duration::from_millis(3));
                std::os::unix::fs::symlink(target, &beside).unwrap();
                fs::rename(&beside, root.join(page)).unwrap();
                std::thread::sleep(Duration::from_millis(3));
            }
        });
        let args = [command.as_ref(), root.as_os_str(), "--format=json".as_ref()];
        let outputs: Vec<common::Output> = (0..40).map(|_| lore(args)).collect();
        done.store(true, Ordering::Relaxed);
        outputs.iter().for_each(&mut look);
    });
}

#[cfg(unix)]
#[test]
fn a_link_that_takes_the_place_of_a_page_is_not_followed() {
    let root = clean_tree("privacy-exchanged");
    let outside = TempDir::new("privacy-exchanged-outside");
    write(&outside, "b.md", "ask jo@corp.test\n");
    write(&root, "z.md", doc("# Z\n"));
    while_a_page_changes(&root, "privacy", "z.md", &outside.join("b.md"), |out| {
        assert!(!out.stdout.contains("email-address"), "{}", out.stdout);
    });
}

/// Every page that `check` counts was also searched, or it is named.
#[cfg(unix)]
#[test]
fn check_names_a_page_that_the_search_could_not_read() {
    let root = clean_tree("check-exchanged");
    write(&root, "clean.txt", doc("# Clean\n"));
    write(&root, "z.md", doc("ask jo@corp.test\n"));
    while_a_page_changes(&root, "check", "z.md", &root.join("clean.txt"), |out| {
        let json: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
        if json["summary"]["documents"] == 302 {
            let mut not_read = json["not_read"].as_array().unwrap().iter();
            let is_named = not_read.any(|one| one["path"] == "z.md") && out.code == 2;
            let is_found = json["summary"]["by_check"]["privacy"] == 1;
            assert!(is_named || is_found, "{}", out.code);
        }
    });
}

#[cfg(unix)]
#[test]
fn privacy_12_a_folder_that_cannot_be_read_ends_with_2() {
    use std::os::unix::fs::PermissionsExt;

    let root = clean_tree("privacy-12");
    write(&root, "drafts/private/a.md", "# A\n");
    let folder = root.join("drafts/private");
    let allow = |mode| fs::set_permissions(&folder, fs::Permissions::from_mode(mode)).unwrap();
    allow(0o000);
    let readable = fs::read_dir(&folder).is_ok();
    let out = privacy_cmd(&root, &[]);
    let json = privacy_cmd(&root, &["--format", "json"]);
    allow(0o755);
    if readable {
        // An administrator may read every folder.
        return;
    }
    let lines: Vec<&str> = out.stdout.lines().collect();
    let first = "1 document read, 0 findings. Not read: 0 files that are not Markdown.";
    let incomplete = "Scan incomplete. Could not read drafts/private/.";
    assert_eq!(lines, [first, GIT, incomplete]);
    assert_eq!((out.code, json.code), (2, 2));
    let json: serde_json::Value = serde_json::from_str(&json.stdout).unwrap();
    assert_eq!(json["not_read"][0]["path"], "drafts/private");
    assert_eq!(json["not_read"][0]["code"], "unreadable-directory");
}

#[test]
fn g29_json_holds_what_the_text_says() {
    let root = clean_tree("privacy-json");
    write(&root, "a.pdf", "x");
    write(&root, "guides/jo@corp.test.md", "on 10.1.2.3\n");
    let json = privacy_cmd(&root, &["--format", "json"]);
    let json: serde_json::Value = serde_json::from_str(&json.stdout).unwrap();
    let wanted = serde_json::json!({
        "schema": "lore-privacy/v2",
        "paths": "shown",
        "has_settings": true,
        "git_history_searched": false,
        "switched_off": [],
        "summary": {
            "documents": 2,
            "findings": 2,
            "by_category": {"network": 1, "path": 0, "secret": 0, "email": 1},
            "allowed_by_settings": 0,
            "allowed_by_options": 0,
            "not_read": 0,
            "left_out": {
                "not_markdown": 1, "symbolic_links": 0, "allow_paths": 0, "exclude": 0,
            },
        },
        "findings": [
            {
                "path": "guides/[hidden].md",
                "line": 1,
                "category": "email",
                "code": "email-address",
                "place": "file-name",
                "message": "private data in the file name (email-address). Rename it, or allow it \
                            under privacy in lore.yaml.",
            },
            {
                "path": "guides/[hidden].md",
                "line": 1,
                "column": 4,
                "category": "network",
                "code": "rfc1918-ip",
                "place": "text",
                "message": "network (rfc1918-ip). Remove it, or allow it under privacy in \
                            lore.yaml.",
                "redacted": "10.[REDACTED]",
            },
        ],
        "not_read": [],
    });
    assert_eq!(json, wanted);
}

#[test]
fn privacy_on_two_thousand_clean_documents_is_deterministic_and_fast() {
    let root = TempDir::new("privacy-bench");
    write(&root, "lore.yaml", CONFIG);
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

#[test]
fn privacy_3_common_sample_values_do_not_stop_and_help_lists_them() {
    let root = TempDir::new("privacy-sample-values");
    write(&root, "lore.yaml", CONFIG);
    write(
        &root,
        "docs/samples.md",
        "\
---
type: doc
owner: docs
status: active
source: repo
last_reviewed: 2026-06-01
---
# Samples

Paths: /home/<user>/work /home/{user}/repo /home/$USER/docs /home/[REDACTED]/a
Emails: a@example.com b@sub.example.com c@example.org d@example.net e@example.invalid
Doc IPs: 192.0.2.1 198.51.100.42 203.0.113.8 2001:db8::1
",
    );
    let clean = lore(["privacy", root.to_str().unwrap()]);
    assert_eq!(clean.code, 0, "{}{}", clean.stdout, clean.stderr);

    // Real account names under /home/ must still be findings, whatever they are called.
    for account in ["user", "alice", "runner"] {
        let account_root = TempDir::new(&format!("privacy-home-{account}"));
        write(&account_root, "lore.yaml", CONFIG);
        write(
            &account_root,
            "docs/path.md",
            format!(
                "---\ntype: doc\nowner: docs\nstatus: active\nsource: repo\nlast_reviewed: 2026-06-01\n---\n# Home\n\nPath: /home/{account}/work\n"
            ),
        );
        let hit = lore(["privacy", account_root.to_str().unwrap()]);
        assert_eq!(
            hit.code, 1,
            "/home/{account} must be a finding: {}{}",
            hit.stdout, hit.stderr
        );
        assert!(
            hit.stdout.contains("path (linux-home-path)"),
            "/home/{account}: {}",
            hit.stdout
        );
    }

    // 192.168.1.1 stays a finding and names how to allow it.
    write(
        &root,
        "docs/lan.md",
        "\
---
type: doc
owner: docs
status: active
source: repo
last_reviewed: 2026-06-01
---
# LAN

Sandbox test IP: 192.168.1.1
",
    );
    let lan = lore(["privacy", root.to_str().unwrap()]);
    assert_eq!(lan.code, 1, "{}{}", lan.stdout, lan.stderr);
    assert!(
        lan.stdout
            .contains("network (rfc1918-ip). Remove it, or allow it under privacy in lore.yaml."),
        "{}",
        lan.stdout
    );

    // `lore privacy --help` prints the single sample list.
    let help = lore(["privacy", "--help"]);
    assert_eq!(help.code, 0);
    for item in [
        "/home/<user>",
        "users.noreply.github.com",
        "[bot]",
        "192.0.2.0/24",
        "198.51.100.0/24",
        "203.0.113.0/24",
        "2001:db8::/32",
        "example.com",
    ] {
        assert!(
            help.stdout.contains(item),
            "missing {item}:\n{}",
            help.stdout
        );
    }
    for banned in ["/home/user", "/home/alice", "/home/runner"] {
        assert!(
            !help.stdout.contains(banned),
            "should not list real account path {banned} as exempt:\n{}",
            help.stdout
        );
    }
}

#[test]
fn privacy_3_github_noreply_exempts_only_placeholders_and_bots_and_masks_real_names() {
    let root = TempDir::new("privacy-noreply-ok");
    write(&root, "lore.yaml", CONFIG);
    write(
        &root,
        "docs/ok.md",
        "\
---
type: doc
owner: docs
status: active
source: repo
last_reviewed: 2026-06-01
---
# Bots and placeholders

Placeholders: <id>+<login>@users.noreply.github.com <login>@users.noreply.github.com {id}+{login}@users.noreply.github.com $USER@users.noreply.github.com
Bots: dependabot[bot]@users.noreply.github.com 12345+name[bot]@users.noreply.github.com name[BOT]@users.noreply.github.com 41898282+github-actions[bot]@users.noreply.github.com
",
    );
    let clean = lore(["privacy", root.to_str().unwrap()]);
    assert_eq!(clean.code, 0, "{}{}", clean.stdout, clean.stderr);

    // Real accounts (and partial placeholders containing a real account name) stay findings.
    for (label, addr) in [
        ("plain", "alice@users.noreply.github.com"),
        ("id-plus-user", "12345+alice@users.noreply.github.com"),
        ("login", "login@users.noreply.github.com"),
        ("partial-placeholder", "<id>+alice@users.noreply.github.com"),
    ] {
        let hit_root = TempDir::new(&format!("privacy-noreply-{label}"));
        write(&hit_root, "lore.yaml", CONFIG);
        write(
            &hit_root,
            "docs/addr.md",
            format!(
                "---\ntype: doc\nowner: docs\nstatus: active\nsource: repo\nlast_reviewed: 2026-06-01\n---\n# Account\n\nAuthor: {addr}\n"
            ),
        );
        let out = lore(["privacy", hit_root.to_str().unwrap()]);
        assert_eq!(
            out.code, 1,
            "{addr} must be a finding: {}{}",
            out.stdout, out.stderr
        );
        assert!(
            out.stdout.contains("email (email-address)"),
            "{addr}: {}",
            out.stdout
        );
    }

    // Real account noreply address in a file name is a finding AND masked.
    let name_root = TempDir::new("privacy-noreply-filename");
    write(&name_root, "lore.yaml", CONFIG);
    write(
        &name_root,
        "docs/12345+realacct@users.noreply.github.com.md",
        "\
---
type: doc
owner: docs
status: active
source: repo
last_reviewed: 2026-06-01
---
# Clean body
",
    );
    let named = lore(["privacy", name_root.to_str().unwrap()]);
    assert_eq!(named.code, 1, "{}{}", named.stdout, named.stderr);
    assert!(
        named
            .stdout
            .contains("docs/[hidden].md:1: private data in the file name (email-address)"),
        "expected masked filename finding:\n{}",
        named.stdout
    );
    assert!(
        !named.stdout.contains("realacct") && !named.stderr.contains("realacct"),
        "filename leaked real account:\n{}{}",
        named.stdout,
        named.stderr
    );
}
