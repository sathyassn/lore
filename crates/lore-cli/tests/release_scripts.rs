//! Tests for release helper scripts (`assemble-checksums.sh` and `collect-licences.sh`).
#![cfg(unix)]

mod common;

mod unix_tests {
    use std::fs;
    use std::path::Path;
    use std::process::Command;

    use crate::common;

    fn repo_root() -> &'static Path {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
    }

    fn write_sha256(dir: &Path, archive: &str) {
        let mut cmd = Command::new("bash");
        cmd.arg("-c")
            .arg(
                "if command -v sha256sum >/dev/null 2>&1; then \
                   sha256sum \"$1\" > \"$1.sha256\"; \
                 else \
                   shasum -a 256 \"$1\" > \"$1.sha256\"; \
                 fi",
            )
            .arg("_")
            .arg(archive)
            .current_dir(dir);
        let out = common::run_lore(&mut cmd);
        assert!(
            out.status.success(),
            "sha256 failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn assemble_checksums_rejects_changed_archive_before_writing_sum() {
        let script = repo_root().join("scripts/assemble-checksums.sh");
        let a = "lore-cli-aarch64-apple-darwin.tar.xz";
        let b = "lore-cli-x86_64-unknown-linux-gnu.tar.xz";

        // Matching archives assemble sha256.sum cleanly.
        let ok_dir = common::scratch("release-sum-ok");
        fs::write(ok_dir.join(a), b"archive-a-bytes").unwrap();
        fs::write(ok_dir.join(b), b"archive-b-bytes").unwrap();
        write_sha256(&ok_dir, a);
        write_sha256(&ok_dir, b);
        let mut cmd = Command::new("bash");
        cmd.arg(&script).arg(&ok_dir).arg(a).arg(b);
        let ok = common::run_lore(&mut cmd);
        assert!(
            ok.status.success(),
            "stdout={} stderr={}",
            String::from_utf8_lossy(&ok.stdout),
            String::from_utf8_lossy(&ok.stderr)
        );
        let sum = fs::read_to_string(ok_dir.join("sha256.sum")).unwrap();
        assert!(sum.contains(a) && sum.contains(b), "{sum}");
        assert!(!ok_dir.join(format!("{a}.sha256")).exists());

        // Mutating one byte of an archive after per-build checksum stops assembly.
        let bad_dir = common::scratch("release-sum-bad");
        fs::write(bad_dir.join(a), b"archive-a-bytes").unwrap();
        fs::write(bad_dir.join(b), b"archive-b-bytes").unwrap();
        write_sha256(&bad_dir, a);
        write_sha256(&bad_dir, b);
        fs::write(bad_dir.join(a), b"archive-a-byteZ").unwrap();
        let mut cmd = Command::new("bash");
        cmd.arg(&script).arg(&bad_dir).arg(a).arg(b);
        let bad = common::run_lore(&mut cmd);
        assert!(!bad.status.success(), "tampered archive must fail");
        let stderr = String::from_utf8_lossy(&bad.stderr);
        assert!(
            stderr.contains(a) && stderr.contains("checksum mismatch"),
            "{stderr}"
        );
        assert!(!bad_dir.join("sha256.sum").exists());
    }

    #[test]
    fn collect_licences_rejects_package_missing_own_licence_despite_nested_foreign_dir() {
        let script = repo_root().join("scripts/collect-licences.sh");
        let base = common::scratch("collect-lic-missing");
        let pkgs = base.join("packages");
        let pkg = pkgs.join("bare-1.0.0");
        fs::create_dir_all(pkg.join("vendor/nested")).unwrap();
        fs::create_dir_all(pkg.join("subcrate")).unwrap();
        fs::write(
            pkg.join("Cargo.toml"),
            "[package]\nname = \"bare\"\nversion = \"1.0.0\"\nlicense = \"MIT\"\n",
        )
        .unwrap();
        // Nested foreign folders hold licence texts, but the package itself has none.
        fs::write(pkg.join("vendor/nested/LICENSE"), "Foreign MIT text\n").unwrap();
        fs::write(
            pkg.join("subcrate/Cargo.toml"),
            "[package]\nname = \"sub\"\nversion = \"0.1.0\"\n",
        )
        .unwrap();
        fs::write(pkg.join("subcrate/LICENSE"), "Subcrate MIT text\n").unwrap();

        let out_file = base.join("THIRD-PARTY-LICENSES.txt");
        let mut cmd = Command::new("bash");
        cmd.arg(&script).arg(&pkgs).arg(&out_file);
        let res = common::run_lore(&mut cmd);
        assert!(!res.status.success(), "missing licence must fail");
        let stderr = String::from_utf8_lossy(&res.stderr);
        assert!(
            stderr.contains("bare-1.0.0") && stderr.contains("no licence text found"),
            "{stderr}"
        );
        assert!(!out_file.exists());
    }

    #[test]
    fn collect_licences_reads_quoted_target_tables_with_tomllib() {
        let script = repo_root().join("scripts/collect-licences.sh");
        let base = common::scratch("collect-lic-quoted");
        let pkgs = base.join("packages");
        let pkg = pkgs.join("quoted-1.2.3");
        fs::create_dir_all(&pkg).unwrap();
        fs::write(
            pkg.join("Cargo.toml"),
            "[package]\n\
             name = \"quoted\"\n\
             version = \"1.2.3\"\n\
             license = \"MIT OR Apache-2.0\"\n\
             \n\
             [target.'cfg(unix)'.dependencies]\n\
             rustix = \"1.1.6\"\n\
             \n\
             [target.\"cfg(target_os = \\\"macos\\\")\".dependencies]\n\
             libc = \"0.2\"\n",
        )
        .unwrap();
        fs::write(pkg.join("LICENSE-MIT"), "MIT Licence Body\n").unwrap();
        fs::write(pkg.join("NOTICE"), "Upstream Notice\n").unwrap();

        let out_file = base.join("THIRD-PARTY-LICENSES.txt");
        let mut cmd = Command::new("bash");
        cmd.arg(&script).arg(&pkgs).arg(&out_file);
        let res = common::run_lore(&mut cmd);
        assert!(
            res.status.success(),
            "stdout={} stderr={}",
            String::from_utf8_lossy(&res.stdout),
            String::from_utf8_lossy(&res.stderr)
        );
        let text = fs::read_to_string(&out_file).unwrap();
        assert!(text.contains("==== quoted-1.2.3"), "{text}");
        assert!(text.contains("license = \"MIT OR Apache-2.0\""), "{text}");
        assert!(text.contains("MIT Licence Body"), "{text}");
        assert!(text.contains("Upstream Notice"), "{text}");
    }

    #[test]
    fn collect_licences_rejects_readme_and_json_files_and_only_includes_real_licences() {
        let script = repo_root().join("scripts/collect-licences.sh");

        // Negative case 1: package holding only README / .json decoys fails.
        let base1 = common::scratch("collect-lic-neg-only");
        let pkgs1 = base1.join("packages");
        let pkg1 = pkgs1.join("decoys-1.0.0");
        fs::create_dir_all(pkg1.join("LICENSES")).unwrap();
        fs::write(
            pkg1.join("Cargo.toml"),
            "[package]\nname = \"decoys\"\nversion = \"1.0.0\"\nlicense = \"MIT\"\n",
        )
        .unwrap();
        fs::write(pkg1.join("README.md"), "Top readme\n").unwrap();
        fs::write(pkg1.join("README-LICENSE.md"), "Readme about license\n").unwrap();
        fs::write(pkg1.join("license.json"), "{\"license\":\"MIT\"}\n").unwrap();
        fs::write(pkg1.join("notice.json"), "{\"notice\":\"none\"}\n").unwrap();
        fs::write(pkg1.join("LICENSES/README.md"), "Licenses folder readme\n").unwrap();
        fs::write(pkg1.join("LICENSES/README"), "Plain licenses readme\n").unwrap();
        fs::write(pkg1.join("LICENSES/metadata.json"), "{\"spdx\":[]}\n").unwrap();
        let out1 = base1.join("THIRD-PARTY-LICENSES.txt");
        let mut cmd1 = Command::new("bash");
        cmd1.arg(&script).arg(&pkgs1).arg(&out1);
        let res1 = common::run_lore(&mut cmd1);
        assert!(!res1.status.success(), "decoys alone must fail");
        let stderr1 = String::from_utf8_lossy(&res1.stderr);
        assert!(
            stderr1.contains("decoys-1.0.0") && stderr1.contains("no licence text found"),
            "{stderr1}"
        );
        assert!(!out1.exists());

        // Negative case 2: alongside real licence files, README and .json are excluded.
        let base2 = common::scratch("collect-lic-neg-mixed");
        let pkgs2 = base2.join("packages");
        let pkg2 = pkgs2.join("mixed-1.0.0");
        fs::create_dir_all(pkg2.join("LICENSES")).unwrap();
        fs::write(
            pkg2.join("Cargo.toml"),
            "[package]\nname = \"mixed\"\nversion = \"1.0.0\"\nlicense = \"MIT OR Apache-2.0\"\n",
        )
        .unwrap();
        fs::write(pkg2.join("LICENSE-MIT"), "Real MIT text\n").unwrap();
        fs::write(pkg2.join("license-apache-2.0"), "Real Apache 2.0 text\n").unwrap();
        fs::write(pkg2.join("LICENSES/Apache-2.0.txt"), "REUSE Apache text\n").unwrap();
        fs::write(pkg2.join("README.md"), "SKIP_TOP_README\n").unwrap();
        fs::write(pkg2.join("license.json"), "SKIP_LICENSE_JSON\n").unwrap();
        fs::write(pkg2.join("notice.json"), "SKIP_NOTICE_JSON\n").unwrap();
        fs::write(pkg2.join("LICENSES/README.md"), "SKIP_DIR_README_MD\n").unwrap();
        fs::write(pkg2.join("LICENSES/README"), "SKIP_DIR_README\n").unwrap();
        fs::write(pkg2.join("LICENSES/metadata.json"), "SKIP_DIR_JSON\n").unwrap();
        let out2 = base2.join("THIRD-PARTY-LICENSES.txt");
        let mut cmd2 = Command::new("bash");
        cmd2.arg(&script).arg(&pkgs2).arg(&out2);
        let res2 = common::run_lore(&mut cmd2);
        assert!(
            res2.status.success(),
            "stdout={} stderr={}",
            String::from_utf8_lossy(&res2.stdout),
            String::from_utf8_lossy(&res2.stderr)
        );
        let text = fs::read_to_string(&out2).unwrap();
        assert!(text.contains("Real MIT text"), "{text}");
        assert!(text.contains("Real Apache 2.0 text"), "{text}");
        assert!(text.contains("REUSE Apache text"), "{text}");
        for forbidden in [
            "SKIP_TOP_README",
            "SKIP_LICENSE_JSON",
            "SKIP_NOTICE_JSON",
            "SKIP_DIR_README_MD",
            "SKIP_DIR_README",
            "SKIP_DIR_JSON",
        ] {
            assert!(!text.contains(forbidden), "unexpected {forbidden}:\n{text}");
        }

        // Case 3: package with a licence and no notice file at all succeeds.
        let base3 = common::scratch("collect-lic-no-notice");
        let pkgs3 = base3.join("packages");
        let pkg3 = pkgs3.join("plain-1.0.0");
        fs::create_dir_all(&pkg3).unwrap();
        fs::write(
            pkg3.join("Cargo.toml"),
            "[package]\nname = \"plain\"\nversion = \"1.0.0\"\nlicense = \"MIT\"\n",
        )
        .unwrap();
        fs::write(pkg3.join("LICENSE-MIT"), "Plain MIT body\n").unwrap();
        let out3 = base3.join("THIRD-PARTY-LICENSES.txt");
        let mut cmd3 = Command::new("bash");
        cmd3.arg(&script).arg(&pkgs3).arg(&out3);
        let res3 = common::run_lore(&mut cmd3);
        assert!(
            res3.status.success(),
            "stdout={} stderr={}",
            String::from_utf8_lossy(&res3.stdout),
            String::from_utf8_lossy(&res3.stderr)
        );
        let text3 = fs::read_to_string(&out3).unwrap();
        assert!(
            text3.contains("==== plain-1.0.0") && text3.contains("Plain MIT body"),
            "{text3}"
        );
    }

    #[test]
    fn readme_install_checksum_block_matches_release_guide_and_stops_when_line_missing() {
        let readme = fs::read_to_string(repo_root().join("README.md")).unwrap();
        let guide = fs::read_to_string(repo_root().join("docs/release.md")).unwrap();
        let mac_block = "\
(tmp=$(mktemp -d) && trap 'rm -rf \"$tmp\"' EXIT &&
  grep -E '^[0-9a-f]{64}  lore-cli-aarch64-apple-darwin\\.tar\\.xz$' sha256.sum > \"$tmp/lore.sum\" &&
  shasum -a 256 --check \"$tmp/lore.sum\" &&
  tar -xJf lore-cli-aarch64-apple-darwin.tar.xz)";
        let linux_block = "\
(tmp=$(mktemp -d) && trap 'rm -rf \"$tmp\"' EXIT &&
  grep -E '^[0-9a-f]{64}  lore-cli-x86_64-unknown-linux-gnu\\.tar\\.xz$' sha256.sum > \"$tmp/lore.sum\" &&
  sha256sum --check \"$tmp/lore.sum\" &&
  tar -xJf lore-cli-x86_64-unknown-linux-gnu.tar.xz)";
        let guide_mac_prefix = "\
(tmp=$(mktemp -d) && trap 'rm -rf \"$tmp\"' EXIT &&
  grep -E '^[0-9a-f]{64}  lore-cli-aarch64-apple-darwin\\.tar\\.xz$' sha256.sum > \"$tmp/lore.sum\" &&
  shasum -a 256 --check \"$tmp/lore.sum\" &&
  tar -xJf lore-cli-aarch64-apple-darwin.tar.xz &&";
        let guide_linux_prefix = "\
(tmp=$(mktemp -d) && trap 'rm -rf \"$tmp\"' EXIT &&
  grep -E '^[0-9a-f]{64}  lore-cli-x86_64-unknown-linux-gnu\\.tar\\.xz$' sha256.sum > \"$tmp/lore.sum\" &&
  sha256sum --check \"$tmp/lore.sum\" &&
  tar -xJf lore-cli-x86_64-unknown-linux-gnu.tar.xz &&";
        assert!(readme.contains(mac_block), "README missing macOS block");
        assert!(readme.contains(linux_block), "README missing Linux block");
        assert!(
            guide.contains(guide_mac_prefix),
            "release.md missing macOS block"
        );
        assert!(
            guide.contains(guide_linux_prefix),
            "release.md missing Linux block"
        );

        let (block, archive) = if cfg!(target_os = "macos") {
            (mac_block, "lore-cli-aarch64-apple-darwin.tar.xz")
        } else {
            (linux_block, "lore-cli-x86_64-unknown-linux-gnu.tar.xz")
        };

        // Missing checksum line: grep stops before checksum check or tar, and an
        // existing lore.sum in the current folder stays untouched.
        let dir = common::scratch("readme-sum-missing");
        let existing_sum = "existing-user-lore-sum\n";
        fs::write(dir.join("lore.sum"), existing_sum).unwrap();
        fs::write(dir.join(archive), b"not-a-valid-tar-archive").unwrap();
        fs::write(
            dir.join("sha256.sum"),
            "0000000000000000000000000000000000000000000000000000000000000000  other-archive.tar.xz\n",
        )
        .unwrap();
        let mut cmd = Command::new("bash");
        cmd.arg("-c").arg(block).current_dir(&dir);
        let out = common::run_lore(&mut cmd);
        assert_eq!(out.status.code(), Some(1), "missing line must exit 1");
        assert!(
            out.stderr.is_empty(),
            "tar or checker must not run when grep misses: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            fs::read_to_string(dir.join("lore.sum")).unwrap(),
            existing_sum,
            "existing lore.sum must stay untouched when line is missing"
        );

        // Matching checksum line: verifies and unpacks, and an existing lore.sum
        // in the current folder still stays untouched.
        let dir_ok = common::scratch("readme-sum-ok");
        fs::write(dir_ok.join("lore.sum"), existing_sum).unwrap();
        let payload = dir_ok.join("payload.txt");
        fs::write(&payload, "verified-payload\n").unwrap();
        let mut tar_cmd = Command::new("tar");
        tar_cmd
            .args(["-cJf", archive, "payload.txt"])
            .current_dir(&dir_ok);
        let tar_res = common::run_lore(&mut tar_cmd);
        assert!(
            tar_res.status.success(),
            "tar create failed: {}",
            String::from_utf8_lossy(&tar_res.stderr)
        );
        fs::remove_file(&payload).unwrap();

        let mut sum_cmd = if cfg!(target_os = "macos") {
            let mut c = Command::new("shasum");
            c.args(["-a", "256", archive]);
            c
        } else {
            let mut c = Command::new("sha256sum");
            c.arg(archive);
            c
        };
        sum_cmd.current_dir(&dir_ok);
        let sum_res = common::run_lore(&mut sum_cmd);
        assert!(sum_res.status.success());
        fs::write(dir_ok.join("sha256.sum"), &sum_res.stdout).unwrap();

        let mut cmd_ok = Command::new("bash");
        cmd_ok.arg("-c").arg(block).current_dir(&dir_ok);
        let out_ok = common::run_lore(&mut cmd_ok);
        assert!(
            out_ok.status.success(),
            "valid block must succeed: stdout={} stderr={}",
            String::from_utf8_lossy(&out_ok.stdout),
            String::from_utf8_lossy(&out_ok.stderr)
        );
        assert_eq!(fs::read_to_string(&payload).unwrap(), "verified-payload\n");
        assert_eq!(
            fs::read_to_string(dir_ok.join("lore.sum")).unwrap(),
            existing_sum,
            "existing lore.sum must stay untouched on valid unpack"
        );
    }

    #[test]
    fn release_archive_os_replace_replaces_symlink_and_refuses_directory() {
        let script = fs::read_to_string(repo_root().join("scripts/release-archive.sh")).unwrap();
        let replace_line =
            "python3 -c 'import os,sys; os.replace(sys.argv[1], sys.argv[2])' \"$staged\" \"$archive\"";
        assert!(
            script.contains(replace_line),
            "release-archive.sh must place the archive via os.replace"
        );
        assert!(
            !script.contains("mv -f \"$staged\" \"$archive\""),
            "release-archive.sh must not use mv -f"
        );
        assert!(
            !script.contains("if [ -L \"$archive\" ] || [ -d \"$archive\" ]; then"),
            "release-archive.sh must remove the racy pre-move link/dir check"
        );

        // Case 1: destination is a symbolic link -> replaced with staged file, link target untouched.
        let dir = common::scratch("release-archive-os-replace");
        let target = dir.join("victim.txt");
        fs::write(&target, "untouched-target\n").unwrap();
        let staged = dir.join("staged.tar.xz");
        fs::write(&staged, "new-archive-bytes\n").unwrap();
        let link_dest = dir.join("out.tar.xz");
        std::os::unix::fs::symlink(&target, &link_dest).unwrap();

        let mut cmd = Command::new("bash");
        cmd.arg("-c")
            .arg(replace_line)
            .env("staged", &staged)
            .env("archive", &link_dest);
        let out = common::run_lore(&mut cmd);
        assert!(
            out.status.success(),
            "os.replace over symlink must succeed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            !fs::symlink_metadata(&link_dest)
                .unwrap()
                .file_type()
                .is_symlink(),
            "destination must now be a regular file, not a symlink"
        );
        assert_eq!(
            fs::read_to_string(&link_dest).unwrap(),
            "new-archive-bytes\n"
        );
        assert_eq!(fs::read_to_string(&target).unwrap(), "untouched-target\n");
        assert!(!staged.exists());

        // Case 2: destination is a directory -> refused, directory and staged file untouched.
        let staged2 = dir.join("staged2.tar.xz");
        fs::write(&staged2, "archive-2\n").unwrap();
        let dir_dest = dir.join("dest-dir");
        fs::create_dir_all(&dir_dest).unwrap();
        fs::write(dir_dest.join("keep.txt"), "keep\n").unwrap();

        let mut cmd2 = Command::new("bash");
        cmd2.arg("-c")
            .arg(replace_line)
            .env("staged", &staged2)
            .env("archive", &dir_dest);
        let out2 = common::run_lore(&mut cmd2);
        assert!(
            !out2.status.success(),
            "os.replace over directory must fail"
        );
        assert!(dir_dest.is_dir());
        assert_eq!(
            fs::read_to_string(dir_dest.join("keep.txt")).unwrap(),
            "keep\n"
        );
        assert_eq!(fs::read_to_string(&staged2).unwrap(), "archive-2\n");
    }
}
