//! No case is forgotten: every case in `docs/cases/` names a test that exists,
//! or a part of Lore that is not offered yet.

mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// The parts that are not offered yet. Take a part off this list when it is
/// offered: from then on, a case that is still `open` for it fails.
const NOT_OFFERED: &[&str] = &["--web", "the call from CodeFlow", "a test of a power cut"];

/// What a case waits for whose whole command, or whose rule, does not exist.
const NOT_BUILT: &str = "not built";

const COMMANDS: &[&str] = &[
    "init", "adopt", "new", "put", "set", "move", "replace", "find", "due", "check", "index",
    "privacy",
];

/// The list whose rules hold for all commands.
const RULES: &str = "every-command";

/// The rules that a command still has to prove, one line for each rule. The
/// tests that the list names now prove a rule for the older commands only. When
/// one of these commands is offered, add its test to the row of the rule, then
/// take the command off the line here.
///
/// Every command is offered now, so no proof is owed.
const PROOF_OWED: &[(&str, &[&str])] = &[];

const HEAD: [&str; 5] = ["#", "Case", "What Lore does", "What the user reads", "Test"];

fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The cells of a table row. `\|` is a bar inside a cell.
fn cells(line: &str) -> Vec<String> {
    let line = line.trim().replace("\\|", "\0");
    let inner = line.strip_prefix('|').unwrap_or(&line);
    let inner = inner.strip_suffix('|').unwrap_or(inner);
    inner
        .split('|')
        .map(|cell| cell.trim().replace('\0', "|"))
        .collect()
}

/// The words and signs of Rust code, without comments, strings and characters.
fn tokens(source: &str) -> Vec<String> {
    let text: Vec<char> = source.chars().collect();
    let at = |i: usize| text.get(i).copied().unwrap_or('\0');
    let mut found = Vec::new();
    let mut i = 0;
    while i < text.len() {
        let c = text[i];
        if c == '/' && at(i + 1) == '/' {
            while i < text.len() && text[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && at(i + 1) == '*' {
            // Block comments may stand in one another.
            let mut depth = 0;
            loop {
                match (at(i), at(i + 1)) {
                    ('/', '*') => (depth, i) = (depth + 1, i + 2),
                    ('*', '/') => (depth, i) = (depth - 1, i + 2),
                    _ => i += 1,
                }
                if depth == 0 || i >= text.len() {
                    break;
                }
            }
        } else if c == '"' || (c == '\'' && (at(i + 1) == '\\' || at(i + 2) == '\'')) {
            // Any other `'` begins a lifetime.
            i += 1;
            while i < text.len() && text[i] != c {
                i += if text[i] == '\\' { 2 } else { 1 };
            }
            i += 1;
        } else if c.is_alphanumeric() || c == '_' {
            let start = i;
            while at(i).is_alphanumeric() || at(i) == '_' {
                i += 1;
            }
            let word: String = text[start..i].iter().collect();
            let mut signs = 0;
            while at(i + signs) == '#' {
                signs += 1;
            }
            if matches!(&*word, "r" | "br" | "cr") && at(i + signs) == '"' {
                // A raw string ends with a quote and as many `#` as before it.
                i += signs + 1;
                while i < text.len() && !(text[i] == '"' && (1..=signs).all(|n| at(i + n) == '#')) {
                    i += 1;
                }
                i += signs + 1;
            } else {
                found.push(word);
            }
        } else {
            if !c.is_whitespace() {
                found.push(c.to_string());
            }
            i += 1;
        }
    }
    found
}

/// The attributes that a test of a case may have. With any other, Cargo may
/// leave the test out, and the case would pass unproven.
const ON_A_TEST: &[&str] = &["test", "cfg(unix)"];

/// The conditions that a file or a module with such a test may have.
const ON_A_MODULE: &[&str] = &["cfg(test)", "cfg(unix)", "cfg(all(test,unix))"];

/// The first condition that is not one of `ON_A_MODULE`.
fn condition(attributes: &[String]) -> Option<String> {
    let mut conditions = attributes.iter().filter(|a| a.starts_with("cfg"));
    conditions.find(|a| !ON_A_MODULE.contains(&&***a)).cloned()
}

/// A test function: the modules of the file it stands in and its name, as
/// `tests::a_test`, and the attribute that may keep it from running.
type Test = (String, Option<String>);

/// What an open brace belongs to.
struct Scope<'a> {
    /// The name, if it is a module.
    module: Option<&'a str>,
    /// The place in the list, if it is a test function.
    test: Option<usize>,
    /// The condition of a module that may leave it out.
    condition: Option<String>,
}

/// The test functions in `source`.
fn tests_in(source: &str) -> Vec<Test> {
    let tokens = tokens(source);
    let at = |i: usize| tokens.get(i).map_or("", |token| &**token);
    let mut found: Vec<Test> = Vec::new();
    let mut of_file = None;
    let mut open: Vec<Scope> = Vec::new();
    let mut module = None;
    let mut test = None;
    let mut attributes: Vec<String> = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        match at(i) {
            "#" if at(i + 1) == "[" || (at(i + 1) == "!" && at(i + 2) == "[") => {
                // With a `!` it belongs to what it stands in.
                let is_inner = at(i + 1) == "!";
                let start = i + 2 + usize::from(is_inner);
                let mut depth = 1;
                i = start;
                while i < tokens.len() {
                    match at(i) {
                        "[" => depth += 1,
                        "]" => depth -= 1,
                        _ => {}
                    }
                    if depth == 0 {
                        break;
                    }
                    i += 1;
                }
                let attribute = tokens[start..i.min(tokens.len())].concat();
                if !is_inner {
                    attributes.push(attribute);
                } else if let Some(n) = open.last().and_then(|scope| scope.test) {
                    found[n].1.get_or_insert(attribute);
                } else if let Some(bad) = condition(&[attribute]) {
                    let of_scope = open.last_mut().map(|scope| &mut scope.condition);
                    of_scope.unwrap_or(&mut of_file).get_or_insert(bad);
                }
            }
            "mod" => module = Some(at(i + 1)),
            "fn" => {
                let is_test = attributes.iter().any(|a| a == "test");
                let modules: Option<Vec<&str>> = open.iter().map(|scope| scope.module).collect();
                test = None;
                if let (true, Some(mut path)) = (is_test, modules) {
                    path.push(at(i + 1));
                    let mut above = open.iter().filter_map(|scope| scope.condition.clone());
                    let mut own = attributes.iter();
                    let own = own.find(|a| !ON_A_TEST.contains(&&***a)).cloned();
                    test = Some(found.len());
                    let bad = of_file.clone().or_else(|| above.next()).or(own);
                    found.push((path.join("::"), bad));
                }
                attributes.clear();
            }
            "{" => {
                let module = module.take();
                open.push(Scope {
                    module,
                    test: test.take(),
                    condition: module.and_then(|_| condition(&attributes)),
                });
                attributes.clear();
            }
            "}" => {
                open.pop();
                attributes.clear();
            }
            ";" => {
                module = None;
                attributes.clear();
            }
            _ => {}
        }
        i += 1;
    }
    found
}

/// What is wrong with the `lists`, each with the name of its command and its
/// text. `offered` says whether a command is offered, and `source` gives the
/// text of a file of the repository.
fn faults(
    lists: &[(&str, &str)],
    not_offered: &[&str],
    offered: &dyn Fn(&str) -> bool,
    source: &dyn Fn(&str) -> Option<String>,
) -> Vec<String> {
    let mut wrong = Vec::new();
    let mut seen: BTreeMap<String, String> = BTreeMap::new();
    for (list, text) in lists {
        if *list != RULES && !COMMANDS.contains(list) {
            wrong.push(format!("{list}: no command has this name"));
        }
        let mut in_cases = false;
        let mut cases = 0;
        for (n, line) in text.lines().enumerate() {
            let place = format!("{list}:{}", n + 1);
            if !line.trim_start().starts_with('|') {
                in_cases = false;
                continue;
            }
            let row = cells(line);
            if row == HEAD {
                in_cases = true;
                continue;
            }
            let is_rule = row.iter().all(|cell| cell.starts_with("--") || cell == "-");
            if !in_cases || is_rule {
                continue;
            }
            cases += 1;
            let [number, _, _, _, test] = row.as_slice() else {
                wrong.push(format!("{place}: a case needs five columns"));
                continue;
            };
            if let Some(first) = seen.insert(number.clone(), place.clone()) {
                wrong.push(format!("{place}: {number} stands in {first} too"));
            }
            if let Some(part) = test.strip_prefix("open:") {
                let part = part.trim();
                // A rule is built with the last command that needs it.
                let is_offered = match (*list, part) {
                    (RULES, NOT_BUILT) => COMMANDS.iter().all(|command| offered(command)),
                    (RULES, _) => COMMANDS.iter().any(|command| offered(command)),
                    (command, _) => offered(command),
                };
                if is_offered && !not_offered.contains(&part) {
                    wrong.push(format!(
                        "{place}: {number} is open, but `{part}` is offered"
                    ));
                }
                continue;
            }
            // A case may name several tests, with a comma between them.
            for named in test.split(',').map(|named| named.trim().trim_matches('`')) {
                let (file, path) = named.split_once("::").unwrap_or((named, ""));
                let mut tests = source(file).map_or(Vec::new(), |text| tests_in(&text));
                tests.retain(|(test, _)| test == path);
                if tests.is_empty() {
                    wrong.push(format!("{place}: {number} names no test: `{named}`"));
                }
                if let Some(bad) = tests.into_iter().find_map(|(_, bad)| bad) {
                    wrong.push(format!(
                        "{place}: {number} names a test that may not run: `{named}` has `{bad}`"
                    ));
                }
            }
        }
        if cases == 0 {
            wrong.push(format!("{list}: no case found"));
        }
    }
    wrong
}

/// The proofs in `owed` that are due, because their command is offered.
fn proofs_due(owed: &[(&str, &[&str])], offered: &dyn Fn(&str) -> bool) -> Vec<String> {
    let mut due = Vec::new();
    for (rule, commands) in owed {
        for command in commands.iter().filter(|command| offered(command)) {
            due.push(format!("{RULES}: {rule} needs a test for `lore {command}`"));
        }
    }
    due
}

/// What is wrong with the lists in `folder`, measured against the program as it
/// is now. The rules and each offered command need a list.
fn faults_in(folder: &Path) -> Vec<String> {
    let mut lists = Vec::new();
    for entry in fs::read_dir(folder).expect("the lists of cases") {
        let path = entry.expect("entry").path();
        assert!(
            path.extension().is_some_and(|e| e == "md"),
            "{} is no list of cases",
            path.display()
        );
        let name = path
            .file_stem()
            .expect("name")
            .to_string_lossy()
            .into_owned();
        lists.push((name, fs::read_to_string(&path).expect("a list of cases")));
    }
    lists.sort();
    let lists: Vec<(&str, &str)> = lists.iter().map(|(n, t)| (&**n, &**t)).collect();
    // An unknown command ends with 2, also when it is asked for its help.
    let offered: BTreeMap<&str, bool> = COMMANDS
        .iter()
        .map(|command| (*command, common::lore([command, "--help"]).code == 0))
        .collect();
    let source = |file: &str| fs::read_to_string(workspace().join(file)).ok();
    let mut wrong = faults(&lists, NOT_OFFERED, &|command| offered[command], &source);
    wrong.extend(proofs_due(PROOF_OWED, &|command| offered[command]));
    let needed = COMMANDS.iter().filter(|command| offered[**command]);
    for name in needed.chain([&RULES]) {
        if !lists.iter().any(|(list, _)| list == name) {
            wrong.push(format!("{name}: the list of its cases is missing"));
        }
    }
    wrong
}

#[test]
fn every_case_has_a_test_or_waits_for_a_part_that_is_not_offered() {
    let wrong = faults_in(&workspace().join("docs/cases"));
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn a_command_that_is_offered_has_to_prove_the_rules() {
    let owed: &[(&str, &[&str])] = &[("G1", &["move", "put"]), ("G2", &["put"])];
    assert_eq!(proofs_due(owed, &|command| command == "set"), [""; 0]);
    assert_eq!(
        proofs_due(owed, &|command| command == "put"),
        [
            "every-command: G1 needs a test for `lore put`",
            "every-command: G2 needs a test for `lore put`"
        ]
    );
    // Each line names a rule of the list once, and commands that exist.
    let list = workspace().join("docs/cases").join(RULES);
    let list = fs::read_to_string(list.with_extension("md")).expect("the rules");
    for (n, (rule, commands)) in PROOF_OWED.iter().enumerate() {
        assert!(list.contains(&format!("\n| {rule} | ")), "{rule}");
        assert!(PROOF_OWED[..n].iter().all(|(other, _)| other != rule));
        assert!(!commands.is_empty(), "{rule}: take the empty line away");
        assert!(commands.iter().all(|c| COMMANDS.contains(c)), "{rule}");
    }
}

/// A folder with a list for the rules and for every command but `without`.
/// Each holds one case, and its test is one of this file.
fn folder_of_lists(name: &str, without: &str) -> PathBuf {
    let folder = common::scratch(name);
    for list in COMMANDS.iter().chain([&RULES]).filter(|l| **l != without) {
        let test = "crates/lore-cli/tests/cases.rs::a_folder_with_every_list_passes";
        let head =
            "| # | Case | What Lore does | What the user reads | Test |\n|---|---|---|---|---|";
        let text = format!("{head}\n| {list}-1 | a | b | c | {test} |\n");
        common::write(&folder, &format!("{list}.md"), text);
    }
    folder
}

#[test]
fn a_folder_with_every_list_passes() {
    let found = faults_in(&folder_of_lists("cases-complete", ""));
    assert_eq!(found, [""; 0]);
}

#[test]
fn a_missing_list_of_an_offered_command_is_found() {
    let found = faults_in(&folder_of_lists("cases-without-check", "check"));
    assert_eq!(found, ["check: the list of its cases is missing"]);
    let found = faults_in(&folder_of_lists("cases-without-rules", RULES));
    assert_eq!(found, ["every-command: the list of its cases is missing"]);
}

#[test]
fn an_empty_folder_is_found() {
    let found = faults_in(&common::scratch("cases-empty"));
    for list in ["check", "index", "privacy", RULES] {
        let fault = format!("{list}: the list of its cases is missing");
        assert!(found.contains(&fault), "{list}: {found:#?}");
    }
}

#[test]
fn only_a_real_test_function_counts() {
    let source = r##"
        //! #[test] fn in_a_doc_comment() {}
        // #[test]
        // fn in_a_comment() {}
        /* #[test] /* fn inner() {} */ fn in_a_block_comment() {} */
        const TEXT: &str = "#[test] fn in_a_string() {} \" {";
        const RAW: &str = r#"#[test] fn in_a_raw_string() {} " {"#;
        const SIGNS: [char; 3] = ['{', '\'', '"'];
        fn a_helper<'a>(text: &'a str) -> &'a str { text }
        #[test]
        const NOT_A_FUNCTION: u8 = 0;
        fn below_a_constant() {}
        #[cfg(test)]
        fn only_built_for_tests() {}
        // #[test]
        fn with_the_attribute_in_a_comment() {}
        #[test]
        #[cfg(unix)]
        /// Says what it proves.
        fn a_test() { fn inside() {} }
        #[cfg(test)]
        mod tests {
            use super::*;
            #[test] pub fn a_test() { if true { return; } }
            mod deeper { #[test] fn another() {} }
            #[test] fn last() {}
        }
        macro_rules! m { () => { #[test] fn in_a_macro() {} } }
    "##;
    let found = tests_in(source);
    let found: Vec<(&str, Option<&str>)> =
        found.iter().map(|(t, a)| (&**t, a.as_deref())).collect();
    assert_eq!(
        found,
        [
            ("a_test", None),
            ("tests::a_test", None),
            ("tests::deeper::another", None),
            ("tests::last", None)
        ]
    );
}

#[test]
fn a_named_test_that_cargo_may_leave_out_is_found() {
    for (source, bad) in [
        ("#[test] #[cfg(any())] fn t() {}", "cfg(any())"),
        ("#[cfg(any())] #[test] fn t() {}", "cfg(any())"),
        ("#[test] #[cfg(not(unix))] fn t() {}", "cfg(not(unix))"),
        ("#[test] #[ignore] fn t() {}", "ignore"),
        ("#[test] #[ignore = \"slow\"] fn t() {}", "ignore="),
        (
            "#[cfg_attr(unix, ignore)] #[test] fn t() {}",
            "cfg_attr(unix,ignore)",
        ),
        ("#[test] #[should_panic] fn t() {}", "should_panic"),
        ("#[test] fn t() { #![cfg(any())] }", "cfg(any())"),
        ("#![cfg(any())] #[test] fn t() {}", "cfg(any())"),
        ("#[cfg(any())] mod m { #[test] fn t() {} }", "cfg(any())"),
        ("mod m { #![cfg(any())] #[test] fn t() {} }", "cfg(any())"),
        (
            "#[cfg(test)] #[cfg(any())] mod m { #[test] fn t() {} }",
            "cfg(any())",
        ),
        (
            "#[cfg(any())] mod m { mod n { #[test] fn t() {} } }",
            "cfg(any())",
        ),
        (
            "#[cfg_attr(unix, cfg(any()))] mod m { #[test] fn t() {} }",
            "cfg_attr(unix,cfg(any()))",
        ),
    ] {
        let found = tests_in(source);
        assert_eq!(found.len(), 1, "{source}");
        assert_eq!(found[0].1.as_deref(), Some(bad), "{source}");
    }
    for source in [
        "#![cfg(unix)] #[test] fn t() {}",
        "#[test] #[cfg(unix)] fn t() {}",
        "#[cfg(all(test, unix))] mod m { #[test] fn t() {} }",
        "#[cfg(any())] mod m { } #[test] fn t() {}",
        "#[cfg(any())] mod m; #[test] fn t() {}",
        "mod m { #![cfg(any())] } #[test] fn t() {}",
        "#[test] fn t() { #[cfg(any())] let a = 1; }",
    ] {
        assert_eq!(tests_in(source)[0].1, None, "{source}");
    }
    let row = "| check-1 | a | b | c | tests/a.rs::a_test_left_out |";
    assert_eq!(
        faults_of(&[("check", &[row])]),
        ["check:5: check-1 names a test that may not run: \
          `tests/a.rs::a_test_left_out` has `cfg(any())`"]
    );
}

/// The faults of small lists, where only `check` is offered, only `style` is
/// not, and `tests/a.rs` holds the tests `a_test` and `tests::a_test`.
fn faults_of(lists: &[(&str, &[&str])]) -> Vec<String> {
    let lists: Vec<(&str, String)> = lists
        .iter()
        .map(|(name, rows)| {
            let head =
                "| # | Case | What Lore does | What the user reads | Test |\n|---|---|---|---|---|";
            (*name, format!("# Cases\n\n{head}\n{}\n", rows.join("\n")))
        })
        .collect();
    let lists: Vec<(&str, &str)> = lists.iter().map(|(n, t)| (*n, &**t)).collect();
    let source = |file: &str| {
        let text = "#[test]\nfn a_test() {}\n\nfn a_helper() {}\n\
                    mod tests {\n#[test]\nfn a_test() {}\n}\n\
                    #[cfg(any())]\n#[test]\nfn a_test_left_out() {}\n";
        (file == "tests/a.rs").then(|| text.to_string())
    };
    faults(&lists, &["style"], &|command| command == "check", &source)
}

#[test]
fn a_list_without_a_fault_passes() {
    let found = faults_of(&[
        (
            "check",
            &[
                "| check-1 | a | b | c | tests/a.rs::a_test |",
                "| check-2 | `[[a\\|b]]` | b | c | open: style |",
                "| check-3 | a | b | c | `tests/a.rs::tests::a_test`, tests/a.rs::a_test |",
            ],
        ),
        ("find", &["| find-1 | a | b | c | open: not built |"]),
        (
            RULES,
            &[
                "| G1 | a | b | c | open: not built |",
                "| G2 | a | b | c | open: style |",
            ],
        ),
    ]);
    assert_eq!(found, [""; 0]);
}

#[test]
fn a_number_that_stands_twice_is_found() {
    let found = faults_of(&[
        (
            "check",
            &[
                "| check-1 | a | b | c | open: style |",
                "| check-1 | a | b | c | open: style |",
            ],
        ),
        ("find", &["| check-1 | a | b | c | open: not built |"]),
    ]);
    assert_eq!(
        found,
        [
            "check:6: check-1 stands in check:5 too",
            "find:5: check-1 stands in check:6 too"
        ]
    );
}

#[test]
fn a_named_test_that_does_not_exist_is_found() {
    let found = faults_of(&[(
        "check",
        &[
            "| check-1 | a | b | c | tests/a.rs::no_such_test |",
            "| check-2 | a | b | c | tests/b.rs::a_test |",
            "| check-3 | a | b | c | tests/a.rs::a_helper |",
            "| check-4 | a | b | c | |",
            "| check-5 | a | b | c | tests/a.rs::wrong_module::a_test |",
        ],
    )]);
    assert_eq!(
        found,
        [
            "check:5: check-1 names no test: `tests/a.rs::no_such_test`",
            "check:6: check-2 names no test: `tests/b.rs::a_test`",
            "check:7: check-3 names no test: `tests/a.rs::a_helper`",
            "check:8: check-4 names no test: ``",
            "check:9: check-5 names no test: `tests/a.rs::wrong_module::a_test`",
        ]
    );
}

#[test]
fn an_open_case_of_an_offered_part_is_found() {
    let found = faults_of(&[
        (
            "check",
            &[
                "| check-1 | a | b | c | open: not built |",
                "| check-2 | a | b | c | open: links |",
            ],
        ),
        ("find", &["| find-1 | a | b | c | open: links |"]),
        (RULES, &["| G1 | a | b | c | open: links |"]),
    ]);
    assert_eq!(
        found,
        [
            "check:5: check-1 is open, but `not built` is offered",
            "check:6: check-2 is open, but `links` is offered",
            "every-command:5: G1 is open, but `links` is offered",
        ]
    );
}

#[test]
fn a_list_that_cannot_be_read_is_found() {
    let found = faults_of(&[
        ("check", &["| check-1 | a | b | open: style |"]),
        ("find", &[]),
        ("search", &["| find-1 | a | b | c | open: style |"]),
    ]);
    assert_eq!(
        found,
        [
            "check:5: a case needs five columns",
            "find: no case found",
            "search: no command has this name",
        ]
    );
}
