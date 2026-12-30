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
}
