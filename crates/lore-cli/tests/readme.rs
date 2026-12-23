//! The first run in the README works as written.

use std::path::Path;
use std::process::Command;

#[test]
fn the_readme_example_prints_what_it_shows() {
    let checkout = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let readme = std::fs::read_to_string(checkout.join("README.md")).unwrap();
    let (_, example) = readme.split_once("```console\n").expect("an example");
    let (example, _) = example.split_once("```").unwrap();

    let mut codes = Vec::new();
    let steps = example.strip_prefix("$ lore ").expect("a lore command");
    for step in steps.split("\n$ lore ") {
        let (command, shown) = step.split_once('\n').unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_lore"))
            .args(command.split(' '))
            .current_dir(&checkout)
            .output()
            .unwrap();
        let printed = String::from_utf8(out.stdout).unwrap();
        assert_eq!(printed.trim_end(), shown.trim_end(), "lore {command}");
        codes.push(out.status.code());
    }
    assert_eq!(codes, [Some(0), Some(1)]);
}
