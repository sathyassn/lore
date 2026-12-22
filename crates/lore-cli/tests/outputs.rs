//! What `lore index` does when a file changes while it runs. The check that
//! `write_outputs` repeats before each replacement stands in for the change.

mod common;
#[allow(dead_code)]
#[path = "../src/outputs.rs"]
mod outputs;

use std::fs;
use std::path::{Path, PathBuf};

use common::{scratch, write};
use lore_core::ArtifactKind::{self, Manifest, Markdown};
use outputs::write_outputs;

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|e| format!("({:?})", e.kind()))
}

fn output(kind: ArtifactKind, path: &Path) -> (ArtifactKind, PathBuf, String) {
    (kind, path.to_path_buf(), "generated\n".to_string())
}

#[test]
fn a_file_that_appears_before_the_reservation_is_kept() {
    let base = scratch("outputs-appears-early");
    let target = base.join("index.md");
    write(&base, "index.md", "hand-written\n");
    let result = write_outputs(&[output(Markdown, &target)], &[false], &|_, _| Ok(true));
    assert_eq!(read(&target), "hand-written\n");
    assert!(result.unwrap_err().contains("appeared"));
    assert_eq!(fs::read_dir(&base).unwrap().count(), 1);
}

#[test]
fn a_file_that_takes_the_place_of_a_reservation_is_kept() {
    let base = scratch("outputs-appears-late");
    let (first, second) = (base.join("index.md"), base.join("manifest.json"));
    write(&base, "index.md", "old\n");
    write(&base, "other.txt", "hand-written\n");
    let check = |kind, _: &Path| {
        if kind == Markdown {
            fs::rename(base.join("other.txt"), &second).unwrap();
        }
        Ok(true)
    };
    let rendered = [output(Markdown, &first), output(Manifest, &second)];
    let result = write_outputs(&rendered, &[true, false], &check);
    assert_eq!(read(&second), "hand-written\n");
    assert!(result.unwrap_err().contains("appeared"));
    assert_eq!(fs::read_dir(&base).unwrap().count(), 2);
}

#[test]
fn an_existing_output_is_checked_again_before_it_is_replaced() {
    let base = scratch("outputs-checked-again");
    let target = base.join("index.md");
    write(&base, "index.md", "hand-written since\n");
    let check = |_, path: &Path| match read(path).as_str() {
        "hand-written since\n" => Err("a source file".to_string()),
        _ => Ok(true),
    };
    let result = write_outputs(&[output(Markdown, &target)], &[true], &check);
    assert_eq!(read(&target), "hand-written since\n");
    assert_eq!(result.unwrap_err(), "a source file");
    assert_eq!(fs::read_dir(&base).unwrap().count(), 1);
}

#[test]
fn a_failed_run_keeps_a_reserved_file_that_was_filled() {
    let base = scratch("outputs-filled");
    let (first, second) = (base.join("index.md"), base.join("manifest.json"));
    write(&base, "index.md", "old\n");
    // Another writer fills the reserved file; then the first move fails.
    let check = |kind, path: &Path| {
        if kind == Markdown {
            fs::write(&second, "of another run\n").unwrap();
            fs::remove_file(path).unwrap();
            fs::create_dir(path).unwrap();
        }
        Ok(true)
    };
    let rendered = [output(Markdown, &first), output(Manifest, &second)];
    assert!(write_outputs(&rendered, &[true, false], &check).is_err());
    assert_eq!(read(&second), "of another run\n");
    assert_eq!(fs::read_dir(&base).unwrap().count(), 2);
}
