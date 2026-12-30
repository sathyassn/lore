//! Every example in the README works as written.

mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::{copy_tree, outside};

/// The examples that end with another status than 0, in their order.
const NOT_0: [(&str, i32); 2] = [
    ("lore check fixtures/journey/before --as-of 2026-06-30", 1),
    ("lore privacy", 1),
];

/// The words of a call as a shell reads them.
fn words(call: &str) -> Vec<String> {
    let mut words = vec![String::new()];
    let mut quote = None;
    for c in call.chars() {
        match quote {
            Some(open) if c == open => quote = None,
            None if c == '\'' || c == '"' => quote = Some(c),
            None if c == ' ' => words.push(String::new()),
            _ => words.last_mut().unwrap().push(c),
        }
    }
    assert_eq!(quote, None, "an open quote in {call}");
    words
}

/// The examples: each a list of calls with what they print.
fn examples(readme: &str) -> Vec<Vec<(String, String)>> {
    let blocks = readme.split("```console\n").skip(1);
    let example = |block: &str| {
        let (block, _) = block.split_once("```").expect("an end");
        let steps = format!("\n{block}");
        let steps = steps.split("\n$ ").skip(1);
        let step = |step: &str| {
            let (call, shown) = step.split_once('\n').unwrap_or((step, ""));
            (call.to_string(), shown.trim_end().to_string())
        };
        steps.map(step).collect()
    };
    blocks.map(example).collect()
}

/// Each example begins in the folder of the checkout, and finds what the ones
/// before it left in the home folder. The checkout is a copy that lies in no
/// repository, with the folders that the examples use.
#[test]
fn the_readme_examples_print_what_they_show() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let top = outside("readme");
    let (checkout, home) = (top.join("checkout"), top.join("home"));
    for name in ["fixtures", "sets"] {
        fs::create_dir_all(checkout.join(name)).unwrap();
        copy_tree(&source.join(name), &checkout.join(name));
    }
    fs::create_dir(&home).unwrap();
    let readme = fs::read_to_string(source.join("README.md")).unwrap();
    let place = |here: &Path, name: &str| match name.strip_prefix("~/") {
        Some(name) => home.join(name),
        None => here.join(name),
    };
    let mut not_0 = Vec::new();
    let mut wrong = String::new();
    let mut calls = 0;
    for example in examples(&readme) {
        let mut here: PathBuf = checkout.clone();
        for (call, shown) in example {
            let call_words = words(&call);
            let all: Vec<&str> = call_words.iter().map(String::as_str).collect();
            match all[..] {
                ["cd", folder] => here = place(&here, folder),
                ["mkdir", folder] => fs::create_dir(place(&here, folder)).unwrap(),
                ["cp", "-R", from, to] => {
                    let to = place(&here, to);
                    fs::create_dir(&to).unwrap();
                    copy_tree(&place(&here, from), &to);
                }
                ["cp", from, to] => {
                    let from = place(&here, from);
                    let to = place(&here, to).join(from.file_name().unwrap());
                    fs::copy(from, to).unwrap();
                }
                ["echo", text, ">", file] => {
                    fs::write(place(&here, file), format!("{text}\n")).unwrap();
                }
                ["lore", ref args @ ..] => {
                    calls += 1;
                    let mut cmd = Command::new(env!("CARGO_BIN_EXE_lore"));
                    cmd.args(args).current_dir(&here).env("HOME", &home);
                    let out = common::run_lore(&mut cmd);
                    let printed = [out.stdout, out.stderr].concat();
                    let printed = String::from_utf8(printed).unwrap();
                    if printed.trim_end() != shown {
                        wrong += &format!("$ {call}\n{printed}\n");
                    }
                    let code = out.status.code().unwrap();
                    if code != 0 {
                        not_0.push((call, code));
                    }
                }
                _ => panic!("the test cannot run {call}"),
            }
        }
    }
    assert!(wrong.is_empty(), "these print something else:\n{wrong}");
    let not_0: Vec<(&str, i32)> = not_0.iter().map(|(c, n)| (&**c, *n)).collect();
    assert_eq!(not_0, NOT_0);
    assert!(calls > 10, "only {calls} calls found");
    // A first-time reader reaches one found entry in the own-documents guide.
    let (_, own) = readme
        .split_once("## Your own documents")
        .expect("own documents section");
    let (own, _) = own.split_once("\n## ").expect("next section");
    assert!(
        own.contains("$ lore find --type bill --where 'progress=open'"),
        "missing lore find step in Your own documents"
    );
}
