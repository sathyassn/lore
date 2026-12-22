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
use outputs::{file_id, write_outputs};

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
    let result = write_outputs(&[output(Markdown, &target)], &[None], &|_, _| Ok(true));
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
    let result = write_outputs(&rendered, &[Some(file_id(&first)), None], &check);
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
    let existed = [Some(file_id(&target))];
    let result = write_outputs(&[output(Markdown, &target)], &existed, &check);
    assert_eq!(read(&target), "hand-written since\n");
    assert_eq!(result.unwrap_err(), "a source file");
    assert_eq!(fs::read_dir(&base).unwrap().count(), 1);
}

#[cfg(unix)]
#[test]
fn an_output_that_became_another_kind_of_file_is_kept() {
    use std::os::unix::fs::{FileTypeExt, PermissionsExt};

    let base = scratch("outputs-changed");
    let run = |name: &str, change: &dyn Fn(&Path)| {
        let target = base.join(name);
        write(&base, name, "old\n");
        let existed = [Some(file_id(&target))];
        let check = |_, path: &Path| {
            change(path);
            Ok(true)
        };
        let result = write_outputs(&[output(Markdown, &target)], &existed, &check);
        (target, result.err().unwrap_or_default())
    };
    let mut wrong = Vec::new();

    let (target, error) = run("read-only.md", &|path| {
        fs::set_permissions(path, fs::Permissions::from_mode(0o444)).unwrap();
    });
    if read(&target) != "old\n" || !error.contains("cannot write") {
        wrong.push(format!("read-only: {error}"));
    }
    let (target, error) = run("replaced.md", &|path| {
        write(&base, "other.txt", "of another program\n");
        fs::rename(base.join("other.txt"), path).unwrap();
    });
    if read(&target) != "of another program\n" || !error.contains("replaced while") {
        wrong.push(format!("replaced: {error}"));
    }
    let (target, error) = run("pipe.md", &|path| {
        fs::remove_file(path).unwrap();
        let made = std::process::Command::new("mkfifo").arg(path).status();
        assert!(made.unwrap().success());
    });
    let is_pipe = fs::metadata(&target).unwrap().file_type().is_fifo();
    if !is_pipe || !error.contains("not a regular file") {
        wrong.push(format!("pipe: {error}"));
    }
    // The link leads to the very file that was checked first.
    let moved = base.join("moved.txt");
    let (target, error) = run("link.md", &|path| {
        fs::rename(path, &moved).unwrap();
        std::os::unix::fs::symlink(&moved, path).unwrap();
    });
    let is_link = target.symlink_metadata().unwrap().is_symlink();
    if !is_link || read(&moved) != "old\n" || !error.contains("not a regular file") {
        wrong.push(format!("link: {error}"));
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert_eq!(fs::read_dir(&base).unwrap().count(), 5);
}

#[cfg(unix)]
#[test]
fn an_output_is_private_until_it_takes_the_permissions_of_its_target() {
    use std::os::unix::fs::PermissionsExt;

    let base = scratch("outputs-permissions");
    let (first, second) = (base.join("index.md"), base.join("manifest.json"));
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    write(&base, "index.md", "old\n");
    fs::set_permissions(&first, fs::Permissions::from_mode(0o644)).unwrap();
    let staged = std::cell::RefCell::new(Vec::new());
    let check = |_, path: &Path| {
        for entry in fs::read_dir(&base).unwrap() {
            let entry = entry.unwrap().path();
            if entry.extension().is_some_and(|e| e == "tmp") {
                staged.borrow_mut().push(mode(&entry));
            }
        }
        // The owner closes the file to others while the run goes on.
        fs::set_permissions(path, fs::Permissions::from_mode(0o600)).unwrap();
        Ok(true)
    };
    let rendered = [output(Markdown, &first), output(Manifest, &second)];
    write_outputs(&rendered, &[Some(file_id(&first)), None], &check).unwrap();
    assert_eq!(read(&first), "generated\n");
    assert_eq!(read(&second), "generated\n");
    // A new output gets what any new file gets here.
    write(&base, "ordinary.txt", "");
    let found = (staged.take(), mode(&first), mode(&second));
    let ordinary = mode(&base.join("ordinary.txt"));
    assert_eq!(found, (vec![0o600, 0o600], 0o600, ordinary));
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
    let existed = [Some(file_id(&first)), None];
    assert!(write_outputs(&rendered, &existed, &check).is_err());
    assert_eq!(read(&second), "of another run\n");
    assert_eq!(fs::read_dir(&base).unwrap().count(), 2);
}
