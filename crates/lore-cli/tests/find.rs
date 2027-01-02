//! `lore find`, case by case. The numbers in the names are those of the list
//! of cases.

mod common;

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use common::{copy_tree, lore, scratch, snapshot, write, Output};
use serde_json::{json, Value};

const TODAY: &str = "2026-12-24";

/// Runs `lore find` in the collection at `root`, as of [`TODAY`].
fn find(root: &Path, args: &[&str]) -> Output {
    let root = root.to_str().unwrap();
    let mut all = vec!["find", "--as-of", TODAY, "--folder", root];
    all.extend(args);
    lore(all)
}

/// The JSON answer of a run that ends with `code`.
fn answer(root: &Path, args: &[&str], code: i32) -> Value {
    let out = find(root, &[args, &["--format", "json"]].concat());
    assert_eq!(out.code, code, "{args:?}: {}{}", out.stderr, out.stdout);
    serde_json::from_str(&out.stdout).unwrap()
}

fn paths(answer: &Value) -> Vec<&str> {
    let results = answer["results"].as_array().unwrap();
    results
        .iter()
        .map(|r| r["path"].as_str().unwrap())
        .collect()
}

/// The lines of a run that ends with 0.
fn lines(root: &Path, args: &[&str]) -> Vec<String> {
    let out = find(root, args);
    assert_eq!(out.code, 0, "{args:?}: {}{}", out.stderr, out.stdout);
    out.stdout.lines().map(str::to_string).collect()
}

/// What a refused question says; nothing else may be printed.
fn refused(root: &Path, args: &[&str]) -> String {
    let out = find(root, args);
    assert_eq!((out.code, out.stdout.as_str()), (2, ""), "{args:?}");
    out.stderr
}

const SETTINGS: &str = "\
labels:
  type: {form: word}
  title: {form: text}
  date: {form: date}
  progress: {form: word, words: {open: To do., active: Under way., done: Finished.}}
  ends: {form: date}
  cancel_by: {form: date}
  last_reviewed: {form: date}
  amount: {form: number}
  person: {form: word}
  provider: {form: text}
  about: {form: path}
  replaced_by: {form: path}
  resource: {form: path}
  tags: {form: list of words}
always_optional: [tags, resource, replaced_by, about, person, provider, last_reviewed]
tag_list: {car: The car., home: The flat.}
types:
  insurance: {optional: [ends, cancel_by]}
  bill: {optional: [progress, amount], allowed: {progress: [open, done]}}
  plan: {optional: [progress, ends]}
  guide: {}
";

/// A fresh collection with [`SETTINGS`].
fn collection(name: &str) -> PathBuf {
    let root = scratch(&format!("find-{name}"));
    write(&root, "lore.yaml", SETTINGS);
    root
}

/// Writes a document; `labels` are further lines of its frontmatter.
fn add(root: &Path, path: &str, doc_type: &str, title: &str, labels: &str, text: &str) {
    let labels = if labels.is_empty() {
        String::new()
    } else {
        format!("{labels}\n")
    };
    write(
        root,
        path,
        format!("---\ntype: {doc_type}\ntitle: {title}\ndate: 2026-01-01\n{labels}---\n\n{text}\n"),
    );
}

/// The insurances of the cases: three end before June, one has ended and one
/// goes on for longer.
fn insurances(name: &str) -> PathBuf {
    let root = collection(name);
    for (file, title, ends) in [
        ("car", "Car insurance", "2027-03-31"),
        ("damage", "Damage to others", "2026-12-31"),
        ("home", "Things in the flat", "2027-06-30"),
        ("old", "Old car insurance", "2026-03-31"),
        ("travel", "Travel insurance", "2027-05-09"),
    ] {
        let path = format!("insurance/{file}.md");
        add(
            &root,
            &path,
            "insurance",
            title,
            &format!("ends: {ends}"),
            "",
        );
    }
    root
}

// The 15 questions of the three sets.

/// A ready set: its examples as a collection, and its questions.
struct Set {
    root: PathBuf,
    questions: String,
}

fn set(name: &str, test: &str) -> Set {
    let source = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../sets")
        .join(name);
    let root = scratch(&format!("find-{test}"));
    copy_tree(&source.join("examples"), &root);
    fs::copy(source.join("lore.yaml"), root.join("lore.yaml")).unwrap();
    Set {
        root,
        questions: fs::read_to_string(source.join("questions.yaml")).unwrap(),
    }
}

impl Set {
    /// The documents that `questions.yaml` lists for the question `id` under
    /// `key`, which is `answer` or `wrong`.
    fn listed(&self, id: &str, key: &str) -> BTreeSet<String> {
        let start = format!("  - id: {id}");
        let mut part = "";
        let mut out = BTreeSet::new();
        let after = self.questions.lines().skip_while(|line| *line != start);
        for line in after.skip(1).take_while(|l| !l.starts_with("  - id: ")) {
            if let Some(document) = line.strip_prefix("      - document: ") {
                if part == key {
                    out.insert(document.to_string());
                }
            } else if let Some(name) = line
                .strip_prefix("    ")
                .filter(|rest| !rest.starts_with(' '))
            {
                part = name.split(':').next().unwrap();
            }
        }
        assert!(!out.is_empty(), "{id} lists no document under {key}");
        out
    }

    /// Asserts that `args` gives exactly the documents that `questions.yaml`
    /// names for `id`, and the whole of `expected` in text and in JSON.
    fn assert_answers(&self, id: &str, args: &[&str], expected: &[&str]) -> Value {
        let answer = self.assert_prints(args, expected);
        let found: BTreeSet<String> = paths(&answer).into_iter().map(str::to_string).collect();
        assert_eq!(found, self.listed(id, "answer"), "{id}");
        answer
    }

    /// Asserts that `args` prints the lines `expected`, in this order, and
    /// that the JSON answer says the same.
    fn assert_prints(&self, args: &[&str], expected: &[&str]) -> Value {
        assert_eq!(lines(&self.root, args), expected);
        let answer = answer(&self.root, args, 0);
        let results = answer["results"].as_array().unwrap();
        assert_eq!(answer["matched"], json!(results.len()));
        assert_eq!(answer["shown"], json!(results.len()));
        let (headline, rest) = (expected[0], &expected[1 + results.len()..]);
        let start = format!("{} of {} document", results.len(), answer["searched"]);
        assert!(headline.starts_with(&start), "{headline}: {start}");
        let quoted = headline.split('"').nth(1).unwrap_or_default();
        let words: Vec<&str> = quoted.split_whitespace().collect();
        // Every count of what is left out has its line, and no other line.
        let mut left_out = json!({"replaced": 0, "ended": 0, "not_labelled": 0});
        for line in rest {
            let (count, what) = line.split_once(' ').unwrap();
            let key = match what {
                _ if what.starts_with("replaced document") => "replaced",
                _ if what.contains("ended already") => "ended",
                _ if what.contains("not labelled yet") => "not_labelled",
                _ => panic!("{line}"),
            };
            left_out[key] = json!(count.parse::<usize>().unwrap());
        }
        for (key, value) in [
            ("schema", json!("lore-find/v1")),
            ("as_of", json!(TODAY)),
            ("paths", json!("revealed")),
            ("words", json!(words)),
            ("left_out", left_out),
            ("not_read", json!([])),
            ("not_compared", json!([])),
            ("links_outside", json!([])),
        ] {
            assert_eq!(answer[key], value, "{key}");
        }
        let show_type = answer["types"].as_array().unwrap().len() > 1;
        for (result, line) in results.iter().zip(&expected[1..]) {
            let text = |key: &str| result[key].as_str().unwrap().to_string();
            let mut parts = vec![text("title")];
            if show_type {
                parts.push(text("type"));
            }
            for (label, values) in result["asked"].as_object().unwrap() {
                let values: Vec<&str> = values
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|value| value.as_str().unwrap())
                    .collect();
                parts.push(if values.is_empty() {
                    format!("no {label}")
                } else {
                    format!("{label} {}", values.join(", "))
                });
            }
            if result["replaced_by"].is_string() {
                parts.push(format!("replaced by {}", text("replaced_by")));
            }
            parts.push(match result["line"].as_u64() {
                Some(number) => format!("{}:{number}: {}", text("path"), text("text")),
                None => text("path"),
            });
            // JSON sorts the labels; the line has them as they were asked.
            let mut printed: Vec<&str> = line.split(" | ").collect();
            printed.sort_unstable();
            parts.sort_unstable();
            assert_eq!(parts, printed);
        }
        answer
    }
}

#[test]
fn find_14_technical_1() {
    set("technical-project", "technical-1").assert_answers(
        "technical-1",
        &["--type", "decision", "--where", "status=stable"],
        &[
            "3 of 5 documents of the type decision match, 3 shown.",
            "No phone app | status stable | decisions/no-phone-app.md",
            "Send the readings every ten minutes | status stable | \
             decisions/send-readings-every-ten-minutes.md",
            "Store the readings in a database | status stable | \
             decisions/store-readings-in-a-database.md",
        ],
    );
}

#[test]
fn find_14_technical_2() {
    set("technical-project", "technical-2").assert_answers(
        "technical-2",
        &[
            "--type",
            "guide",
            "--where",
            "status=stable",
            "--where",
            "last_reviewed<2026-01-01",
            "--or-missing",
        ],
        &[
            "2 of 5 documents of the type guide match (1 with last_reviewed, 1 without), 2 shown.",
            "Read the log | status stable | no last_reviewed | guides/read-the-log.md",
            "Replace the battery | status stable | last_reviewed 2025-05-03 | \
             guides/replace-the-battery.md",
        ],
    );
}

#[test]
fn find_14_technical_3() {
    set("technical-project", "technical-3").assert_answers(
        "technical-3",
        &[
            "--type",
            "plan",
            "--where",
            "progress=active",
            "--ends-before",
            "2026-12-24",
        ],
        &[
            "1 of 4 documents of the type plan match, 1 shown.",
            "Put a second station at the pond | progress active | ends 2026-12-15 | \
             plans/second-station-at-the-pond.md",
        ],
    );
}

#[test]
fn find_14_technical_4() {
    set("technical-project", "technical-4").assert_answers(
        "technical-4",
        &["--where", "tags=storage", "--all"],
        &[
            "9 of 21 documents match, 9 shown.",
            "Store the readings in a database | tags storage, backup | \
             decisions/store-readings-in-a-database.md",
            "Store the readings in one file | tags storage | \
             replaced by /decisions/store-readings-in-a-database.md | \
             decisions/store-readings-in-one-file.md",
            "The station keeps only one reading | tags hardware, network, storage | \
             faults/station-keeps-only-one-reading.md",
            "Copy the readings file by hand | tags storage, backup | \
             replaced by /guides/restore-the-database.md | guides/copy-the-readings-file.md",
            "Restore the database from a backup | tags storage, backup | \
             guides/restore-the-database.md",
            "Move the readings to the database | tags storage | plans/move-to-the-database.md",
            "Columns of the readings table | tags storage | \
             references/columns-of-the-readings-table.md",
            "Readings missing in July | tags network, storage | \
             reports/2026-07-21-readings-missing.md",
            "Restore test in November | tags storage, backup | \
             reports/2026-11-12-restore-test.md",
        ],
    );
}

#[test]
fn find_14_technical_5() {
    let set = set("technical-project", "technical-5");
    let args = ["readings in one file", "--type", "decision", "--all"];
    let old = "decisions/store-readings-in-one-file.md";
    assert!(set.listed("technical-5", "wrong").contains(old));
    let holds = set.listed("technical-5", "answer");
    assert_eq!(holds.len(), 1);
    let holds = format!("/{}", holds.first().unwrap());

    let answer = set.assert_prints(
        &args,
        &[
            "5 of 5 documents of the type decision match \"readings in one file\" (2 with all \
             words, 3 with some), 5 shown.",
            "Store the readings in one file | \
             replaced by /decisions/store-readings-in-a-database.md | \
             decisions/store-readings-in-one-file.md:10: # Store the readings in one file",
            "Store the readings in a database | \
             decisions/store-readings-in-a-database.md:9: # Store the readings in a database",
            "Send the readings every ten minutes | \
             decisions/send-readings-every-ten-minutes.md:9: # Send the readings every ten \
             minutes",
            "Show the readings to everybody | \
             decisions/show-the-readings-to-everybody.md:9: # Show the readings to everybody",
            "No phone app | decisions/no-phone-app.md:9: # No phone app",
        ],
    );
    assert_eq!(paths(&answer)[0], old);
    assert_eq!(answer["results"][0]["replaced_by"], json!(holds));
}

#[test]
fn find_14_project_1() {
    set("personal-project", "project-1").assert_answers(
        "project-1",
        &["--type", "idea", "--where", "progress=open"],
        &[
            "2 of 4 documents of the type idea match, 2 shown.",
            "Build a cold frame from an old window | progress open | ideas/build-a-cold-frame.md",
            "Grow mushrooms in the cellar | progress open | ideas/grow-mushrooms-in-the-cellar.md",
        ],
    );
}

#[test]
fn find_14_project_2() {
    set("personal-project", "project-2").assert_answers(
        "project-2",
        &["--type", "purchase", "--where", "ends>=2026-12-24"],
        &[
            "2 of 5 documents of the type purchase match, 2 shown.",
            "Soil moisture meter | ends 2027-06-14 | purchases/2025-06-14-soil-moisture-meter.md",
            "Watering timer | ends 2028-04-12 | purchases/2026-04-12-watering-timer.md",
        ],
    );
}

#[test]
fn find_14_project_3() {
    let answer = set("personal-project", "project-3").assert_answers(
        "project-3",
        &[
            "--type",
            "purchase",
            "--where",
            "date>=2026-01-01",
            "--where",
            "date<=2026-12-31",
        ],
        &[
            "3 of 5 documents of the type purchase match, 3 shown.",
            "Two planter boxes | date 2026-03-07 | purchases/2026-03-07-planter-boxes.md",
            "Watering timer | date 2026-04-12 | purchases/2026-04-12-watering-timer.md",
            "Seeds for spring | date 2026-12-05 | purchases/2026-12-05-seeds-for-spring.md",
        ],
    );
    // Lore adds nothing up; the amounts stand there as they were written.
    let amounts: Vec<&str> = answer["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["labels"]["amount"].as_str().unwrap())
        .collect();
    assert_eq!(amounts, ["84.00", "39.90", "18.75"]);
}

#[test]
fn find_14_project_4() {
    set("personal-project", "project-4").assert_answers(
        "project-4",
        &["--where", "tags=herbs"],
        &[
            "6 of 19 documents match, 6 shown.",
            "What basil needs | tags herbs, watering | notes/what-basil-needs.md",
            "Herbs for next spring | tags herbs | plans/herbs-for-next-spring.md",
            "Two planter boxes | tags tomatoes, herbs | purchases/2026-03-07-planter-boxes.md",
            "Seeds for spring | tags herbs | purchases/2026-12-05-seeds-for-spring.md",
            "Planter boxes from a carpenter | tags tomatoes, herbs | \
             quotes/2026-02-27-planter-boxes-from-a-carpenter.md",
            "Basil from the supermarket | tags herbs | \
             results/2026-08-20-basil-from-the-supermarket.md",
        ],
    );
}

#[test]
fn find_14_project_5() {
    set("personal-project", "project-5").assert_answers(
        "project-5",
        &["--type", "result", "--where", "about.progress=done"],
        &[
            "2 of 3 documents of the type result match, 2 shown.",
            "Watering with a timer, first summer | about.progress done | \
             results/2026-09-05-watering-in-summer.md",
            "Tomato harvest 2026 | about.progress done | results/2026-10-03-tomato-harvest.md",
        ],
    );
}

#[test]
fn find_14_affairs_1() {
    let answer = set("personal-affairs", "affairs-1").assert_answers(
        "affairs-1",
        &["--type", "insurance", "--ends-before", "2027-06-01"],
        &[
            "3 of 4 documents of the type insurance match, 3 shown. 1 has ended already.",
            "Car insurance | ends 2027-03-31 | insurance/car.md",
            "Insurance for damage we cause to others | ends 2026-12-31 | \
             insurance/damage-to-others.md",
            "Travel insurance | ends 2027-05-09 | insurance/travel.md",
            "1 has ended already. Show it with --all.",
        ],
    );
    assert_eq!(answer["left_out"]["ended"], json!(1));
}

#[test]
fn find_14_affairs_2() {
    set("personal-affairs", "affairs-2").assert_answers(
        "affairs-2",
        &["--type", "bill", "--where", "progress=open"],
        &[
            "2 of 4 documents of the type bill match, 2 shown.",
            "Dentist, visit in December | progress open | bills/2026-12-04-dentist.md",
            "Electricity for November | progress open | bills/2026-12-08-electricity.md",
        ],
    );
}

#[test]
fn find_14_affairs_3() {
    set("personal-affairs", "affairs-3").assert_answers(
        "affairs-3",
        &[
            "--where",
            "cancel_by>=2026-12-24",
            "--where",
            "cancel_by<=2027-02-28",
        ],
        &[
            "2 of 28 documents match, 2 shown.",
            "Internet at home | cancel_by 2027-01-31 | contracts/internet-at-home.md",
            "Car insurance | cancel_by 2027-02-28 | insurance/car.md",
        ],
    );
}

#[test]
fn find_14_affairs_4() {
    set("personal-affairs", "affairs-4").assert_answers(
        "affairs-4",
        &[
            "--type",
            "health",
            "--type",
            "identity",
            "--where",
            "person=child",
        ],
        &[
            "4 of 8 documents of the types health, identity match, 4 shown.",
            "Tetanus vaccination of the child | health | person child | \
             health/2024-10-08-tetanus-vaccination-child.md",
            "Yearly examination of the child | health | person child | \
             health/2026-09-22-yearly-examination-child.md",
            "Birth certificate of the child | identity | person child | \
             identity/birth-certificate-child.md",
            "Passport of the child | identity | person child | identity/passport-child.md",
        ],
    );
}

#[test]
fn find_14_affairs_5() {
    set("personal-affairs", "affairs-5").assert_answers(
        "affairs-5",
        &["--where", "year=2026"],
        &[
            "4 of 28 documents match, 4 shown.",
            "Dentist, visit in December | year 2026 | bills/2026-12-04-dentist.md",
            "Receipt for a donation | year 2026 | tax/2026-11-24-donation.md",
            "Tax return for 2026 | year 2026 | tax/2026-12-10-return-for-2026.md",
            "Receipt for child care | year 2026 | tax/2026-12-18-child-care.md",
        ],
    );
}

// The other cases.

#[test]
fn find_1_the_first_line_says_how_many_match() {
    let root = insurances("1");
    assert_eq!(
        lines(&root, &["--type=insurance", "--where=ends<2027-06-01"]),
        [
            "3 of 4 documents of the type insurance match, 3 shown. 1 has ended already.",
            "Car insurance | ends 2027-03-31 | insurance/car.md",
            "Damage to others | ends 2026-12-31 | insurance/damage.md",
            "Travel insurance | ends 2027-05-09 | insurance/travel.md",
            "1 has ended already. Show it with --all.",
        ]
    );
}

#[test]
fn find_2_words_best_match_first() {
    let root = collection("2");
    add(
        &root,
        "a.md",
        "guide",
        "Pump",
        "",
        "Water runs.\n\nMore water.",
    );
    add(&root, "b.md", "guide", "Pump", "", "# Water\n");
    add(&root, "c.md", "guide", "Water", "", "");
    add(
        &root,
        "d.md",
        "guide",
        "Pump",
        "",
        "The water made some damage.",
    );
    add(&root, "e.md", "guide", "Pump", "", "Dry.");
    assert_eq!(
        lines(&root, &["water", "damage"]),
        [
            "4 of 5 documents match \"water damage\" (1 with both words, 3 with one), 4 shown.",
            "Pump | d.md:7: The water made some damage.",
            // Title, then heading, then text.
            "Water | c.md:3: title: Water",
            "Pump | b.md:7: # Water",
            "Pump | a.md:7: Water runs.",
        ]
    );
    let json = answer(&root, &["water damage"], 0);
    assert_eq!(json["with_all_words"], json!(1));
    assert_eq!(json["results"][0]["words_found"], json!(2));
}

#[test]
fn find_2_a_tag_counts_like_a_title() {
    let root = collection("2-tags");
    add(&root, "a.md", "guide", "Pump", "", "# Car\n");
    add(&root, "b.md", "guide", "Pump", "tags: [home, car]", "");
    assert_eq!(
        lines(&root, &["car"])[1..],
        ["Pump | b.md:5: tags: home, car", "Pump | a.md:7: # Car"]
    );
}

#[test]
fn find_2_words_and_labels_together() {
    let root = insurances("2-both");
    add(&root, "bills/car.md", "bill", "Car repair", "", "");
    let answer = answer(&root, &["car", "--type", "insurance"], 0);
    assert_eq!(paths(&answer), ["insurance/car.md", "insurance/old.md"]);
}

#[test]
fn find_3_more_results_than_shown() {
    let root = collection("3");
    for i in 10..47 {
        add(&root, &format!("{i}.md"), "guide", "Pump", "", "");
    }
    let shown = lines(&root, &["--type", "guide"]);
    assert_eq!(
        shown[0],
        "37 of 37 documents of the type guide match, 20 shown. All with --limit 37."
    );
    assert_eq!(shown.len(), 21);
    assert_eq!(
        lines(&root, &["--type", "guide", "--limit", "37"]).len(),
        38
    );
    let json = answer(&root, &["pump", "--limit", "5"], 0);
    assert_eq!((&json["matched"], &json["shown"]), (&json!(37), &json!(5)));
    assert_eq!(paths(&json).len(), 5);
    for bad in ["0", "-1", "x"] {
        assert!(refused(&root, &["pump", "--limit", bad]).contains("above 0"));
    }
}

#[test]
fn find_4_nothing_matches() {
    let root = insurances("4");
    assert_eq!(
        lines(&root, &["submarine"]),
        ["0 of 5 documents match \"submarine\"."]
    );
    assert_eq!(
        lines(&root, &["--type", "bill"]),
        ["0 of 0 documents of the type bill match."]
    );
}

#[test]
fn find_5_umlauts_in_both_ways_a_mac_stores_them() {
    let root = collection("5");
    add(&root, "a.md", "bill", "Strom", "", "Die Gebühr steigt.");
    add(
        &root,
        "b.md",
        "bill",
        "Strom",
        "",
        "Die Gebu\u{308}hr steigt.",
    );
    add(&root, "c.md", "bill", "Strom", "", "In der Straße.");
    for word in ["gebuehr", "gebuhr", "Gebühr", "GEBU\u{308}HR"] {
        assert_eq!(
            paths(&answer(&root, &[word], 0)),
            ["a.md", "b.md"],
            "{word}"
        );
    }
    assert_eq!(paths(&answer(&root, &["STRASSE"], 0)), ["c.md"]);
    assert_eq!(
        lines(&root, &["gebuehr"])[1],
        "Strom | a.md:7: Die Gebühr steigt."
    );
}

#[test]
fn find_6_the_text_inside_a_pdf_is_not_searched() {
    let root = collection("6");
    write(&root, "policy.pdf", "%PDF-1.4 hail");
    add(
        &root,
        "a.md",
        "insurance",
        "Car",
        "resource: policy.pdf",
        "",
    );
    assert_eq!(
        lines(&root, &["hail"]),
        [
            "0 of 1 document match \"hail\".",
            "Of PDFs only the notes are searched (1 note).",
        ]
    );
    // The name of the file is found through its note.
    assert_eq!(
        lines(&root, &["policy"])[1],
        "Car | a.md:5: resource: policy.pdf"
    );
}

#[test]
fn find_7_an_unknown_label_word_or_type_stops() {
    let root = insurances("7");
    add(&root, "note.md", "guide", "Pump", "", "");
    for (args, message) in [
        (
            &["--where", "endz>2027-01-01"][..],
            "--where endz: no such label. Did you mean \"ends\"?",
        ),
        (
            &["--endz-before", "2027-01-01"],
            "--endz-before: no such label. Did you mean \"ends\"?",
        ),
        (
            &["--missing", "last_revewed"],
            "--missing last_revewed: no such label. Did you mean \"last_reviewed\"?",
        ),
        (
            &["--where", "about.progres=done"],
            "--where about.progres: no such label. Did you mean \"progress\"?",
        ),
        (
            &["--where", "submarine=1"],
            "--where submarine: no such label. The labels stand in lore.yaml.",
        ),
        (
            &["--type", "insurence"],
            "--type insurence: no such type. Did you mean \"insurance\"?",
        ),
        (
            &["--type", "x"],
            "--type x: no such type. The types: insurance, bill, plan, guide.",
        ),
        (
            &["--where", "progress=opne"],
            "--where progress=opne: no such word in progress. Did you mean \"open\"?",
        ),
        (
            &["--type", "bill", "--where", "progress=late"],
            "--where progress=late: no such word in progress. Its words: open, done.",
        ),
        (
            &["--where", "tags=cra"],
            "--where tags=cra: no such word in tags. Did you mean \"car\"?",
        ),
        (
            &["--where", "title.date=2026-01-01"],
            "--where title.date: title leads to no document. Only a label of the form path does.",
        ),
    ] {
        assert_eq!(refused(&root, args), format!("lore: {message}\n"));
    }
}

#[test]
fn find_7_a_word_that_a_document_has_is_known() {
    let root = collection("7-in-use");
    add(&root, "a.md", "bill", "A", "tags: [garden]", "");
    add(&root, "b.md", "letter", "B", "", "");
    // Neither stands in lore.yaml.
    assert_eq!(
        paths(&answer(&root, &["--where", "tags=garden"], 0)),
        ["a.md"]
    );
    assert_eq!(paths(&answer(&root, &["--type", "letter"], 0)), ["b.md"]);
}

#[test]
fn find_8_and_g16_a_date_in_the_question_that_does_not_exist() {
    let root = insurances("8");
    assert_eq!(
        refused(&root, &["--ends-before", "2027-06-31"]),
        "lore: --ends-before \"2027-06-31\" is not a date. Write a real day as YYYY-MM-DD.\n"
    );
    for bad in ["2027-06-31", "2027", "31.05.2027", "tomorrow"] {
        let message = refused(&root, &["--where", &format!("ends<{bad}")]);
        assert!(
            message.contains(&format!("\"{bad}\" is not a date")),
            "{message}"
        );
    }
    assert!(refused(&root, &["a", "--as-of", "2027-02-30"]).contains("is not a date"));
    assert!(refused(&root, &["--where", "amount>ten"]).contains("\"ten\" is not a number"));
    assert!(refused(&root, &["--person-before", "2027-01-01"]).contains("person holds no date"));
    assert!(refused(&root, &["--where", "person<m"]).contains("Compare it with =."));
}

#[test]
fn find_9_a_replaced_document_is_left_out_and_counted() {
    let root = collection("9");
    add(&root, "new.md", "guide", "New pump", "", "");
    add(
        &root,
        "old.md",
        "guide",
        "Old pump",
        "replaced_by: /new.md",
        "",
    );
    for args in [&["pump"][..], &["--type", "guide"]] {
        let shown = lines(&root, args);
        assert!(shown[0].starts_with("1 of 1 document "), "{shown:?}");
        assert!(shown[1].starts_with("New pump | "), "{shown:?}");
        assert_eq!(
            shown[2..],
            ["1 replaced document not shown. Show it with --all."]
        );
    }
    assert_eq!(
        lines(&root, &["--type", "guide", "--all"]),
        [
            "2 of 2 documents of the type guide match, 2 shown.",
            "New pump | new.md",
            "Old pump | replaced by /new.md | old.md",
        ]
    );
}

#[test]
fn find_9_a_successor_that_is_no_file_hides_nothing() {
    let root = collection("9-gone");
    write(
        &root,
        "lore.yaml",
        format!("{SETTINGS}exclude: ['cellar/**', next]\n"),
    );
    // The settings leave out "next", but not this name.
    add(&root, "next#draft.md", "bill", "Draft", "", "");
    write(&root, "papers/new.pdf", "a paper");
    write(&root, "cellar/there.md", "# There\n");
    let mut number = 0;
    let mut old = |by: &str| {
        number += 1;
        let labels = format!("replaced_by: {by}");
        let name = format!("old-{number:02}.md");
        add(&root, &name, "guide", &format!("Old {number}"), &labels, "");
    };
    // These still hide the old document.
    for found in [
        "papers/new.pdf",
        "/Papers/New.pdf",
        "papers/new.pdf#page",
        "next#draft.md",
        "https://example.org/new",
        "../elsewhere.md",
    ] {
        old(found);
    }
    // These do not.
    for lost in [
        "gone.md",
        "/papers/gone.md",
        "papers",
        "cellar/there.md",
        "cellar/gone.md",
        "[gone.md, cellar/gone.md]",
    ] {
        old(lost);
    }
    let left_out = "the file in replaced_by is left out by the settings";
    let remarks = [
        "replaced_by gone.md leads to no file",
        "replaced_by /papers/gone.md leads to no file",
        "replaced_by papers leads to no file",
        left_out,
        left_out,
        &format!("replaced_by gone.md leads to no file, {left_out}"),
    ];
    let mut expected = vec!["6 of 6 documents of the type guide match, 6 shown.".to_string()];
    for (n, remark) in (7..).zip(remarks) {
        expected.push(format!("Old {n} | {remark} | old-{n:02}.md"));
    }
    expected.push("6 replaced documents not shown. Show them with --all.".to_string());
    // The paper has no note.
    expected.push("1 file is not labelled yet and is not in this answer.".to_string());
    let args = ["--type", "guide"];
    assert_eq!(lines(&root, &args), expected);

    let answer = answer(&root, &args, 0);
    let results = answer["results"].as_array().unwrap();
    for (result, remark) in results.iter().zip(remarks) {
        assert_eq!(result["successor_not_found"], remark);
        assert!(result.get("replaced_by").is_none());
    }
    let hidden = find(&root, &["--type", "guide", "--hide-paths"]);
    assert_eq!(hidden.code, 0);
    for part in ["gone", "papers", "cellar"] {
        assert!(!hidden.stdout.contains(part), "{}", hidden.stdout);
    }
}

#[test]
fn find_9_one_successor_of_several_that_is_no_file_hides_nothing() {
    let root = collection("9-list");
    write(
        &root,
        "lore.yaml",
        format!("{SETTINGS}exclude: ['cellar/**']\n"),
    );
    add(&root, "new.md", "bill", "New", "", "");
    add(&root, "newer.md", "bill", "Newer", "", "");
    for (name, by) in [
        ("a", "[gone.md, new.md]"),
        ("b", "[new.md, cellar/x.md, newer.md]"),
        ("c", "[new.md, newer.md]"),
    ] {
        let labels = format!("replaced_by: {by}");
        add(&root, &format!("{name}.md"), "guide", name, &labels, "");
    }
    let shown = [
        "a | replaced by new.md | replaced_by gone.md leads to no file | a.md",
        "b | replaced by new.md, newer.md | the file in replaced_by is left out by the settings \
         | b.md",
    ];
    let args = ["--type", "guide"];
    assert_eq!(
        lines(&root, &args),
        [
            "2 of 2 documents of the type guide match, 2 shown.",
            shown[0],
            shown[1],
            "1 replaced document not shown. Show it with --all.",
        ]
    );
    assert_eq!(
        lines(&root, &["--type", "guide", "--all"])[1..],
        [
            shown[0],
            shown[1],
            "c | replaced by new.md, newer.md | c.md"
        ]
    );
    let first = &answer(&root, &args, 0)["results"][0];
    assert_eq!(first["replaced_by"], "new.md");
    assert_eq!(
        first["successor_not_found"],
        "replaced_by gone.md leads to no file"
    );
}

#[test]
fn find_9_two_documents_that_replace_each_other_are_both_shown() {
    let root = collection("9-circle");
    add(&root, "a.md", "guide", "A", "replaced_by: b.md", "");
    add(&root, "b.md", "guide", "B", "replaced_by: a.md", "");
    add(&root, "c.md", "guide", "C", "replaced_by: c.md", "");
    // Leads into the circle, so its successor is shown.
    add(
        &root,
        "before.md",
        "guide",
        "Before",
        "replaced_by: a.md",
        "",
    );
    let args = ["--type", "guide"];
    assert_eq!(
        lines(&root, &args),
        [
            "3 of 3 documents of the type guide match, 3 shown.",
            "A | replaced_by b.md leads back to this document | a.md",
            "B | replaced_by a.md leads back to this document | b.md",
            "C | replaced_by c.md leads back to this document | c.md",
            "1 replaced document not shown. Show it with --all.",
        ]
    );
    let json = answer(&root, &args, 0);
    assert_eq!(paths(&json), ["a.md", "b.md", "c.md"]);
    assert_eq!(json["left_out"]["replaced"], json!(1));
    assert_eq!(
        json["results"][0]["successor_not_found"],
        "replaced_by b.md leads back to this document"
    );
    assert!(json["results"][0].get("replaced_by").is_none());
    assert_eq!(
        json["results"][1]["successor_not_found"],
        "replaced_by a.md leads back to this document"
    );
    assert_eq!(
        json["results"][2]["successor_not_found"],
        "replaced_by c.md leads back to this document"
    );
    let hidden = find(&root, &["--type", "guide", "--hide-paths"]);
    assert_eq!(hidden.code, 0, "{}", hidden.stderr);
    for name in ["a.md", "b.md", "c.md"] {
        assert!(!hidden.stdout.contains(name), "{}", hidden.stdout);
    }

    // The same when successors are named by id.
    let by_id = scratch("find-9-circle-id");
    write(
        &by_id,
        "lore.yaml",
        "labels:\n  type: {form: word}\n  title: {form: text}\n  date: {form: date}\n  \
         id: {form: text}\n  replaced_by: {form: text}\n\
         types:\n  note: {successor: {form: id}, optional: [id, replaced_by]}\n",
    );
    add(&by_id, "a.md", "note", "A", "id: N-1\nreplaced_by: N-2", "");
    add(&by_id, "b.md", "note", "B", "id: N-2\nreplaced_by: N-1", "");
    assert_eq!(
        lines(&by_id, &["--type", "note"]),
        [
            "2 of 2 documents of the type note match, 2 shown.",
            "A | replaced_by N-2 leads back to this document | a.md",
            "B | replaced_by N-1 leads back to this document | b.md",
        ]
    );
}

#[test]
fn find_9_an_unreadable_replaced_by_hides_nothing_and_stops() {
    let root = collection("9-unreadable");
    add(&root, "a.md", "guide", "A", "replaced_by: {to: new.md}", "");
    add(&root, "new.md", "guide", "New", "", "");
    let expected = [
        "2 of 2 documents of the type guide match, 2 shown.",
        "A | replaced_by holds no path | a.md",
        "New | new.md",
        "Not compared: a.md:5: replaced_by holds neither a value nor a list of values. \
         Write one of them.",
    ];
    for args in [&["--type", "guide"][..], &["--type", "guide", "--all"]] {
        let out = find(&root, args);
        assert_eq!(out.code, 2, "{args:?}: {}{}", out.stderr, out.stdout);
        assert_eq!(out.stdout.lines().collect::<Vec<_>>(), expected);
    }
    let json = answer(&root, &["--type", "guide"], 2);
    assert_eq!(paths(&json), ["a.md", "new.md"]);
    assert_eq!(json["left_out"]["replaced"], json!(0));
    assert_eq!(
        json["results"][0]["successor_not_found"],
        "replaced_by holds no path"
    );
    assert!(json["results"][0].get("replaced_by").is_none());
    assert_eq!(json["not_compared"][0]["path"], json!("a.md"));
    assert_eq!(json["not_compared"][0]["line"], json!(5));
    assert_eq!(json["not_compared"][0]["cause"], json!("not-a-value"));

    let hidden = find(&root, &["--type", "guide", "--hide-paths"]);
    assert_eq!(hidden.code, 2, "{}", hidden.stderr);
    for name in ["a.md", "new.md"] {
        assert!(!hidden.stdout.contains(name), "{}", hidden.stdout);
    }
}

#[test]
fn find_10_g4_and_g5_a_document_that_could_not_be_read() {
    let root = insurances("10");
    write(
        &root,
        "insurance/bad.md",
        "---\ntype: insurance\ntitle [A\n---\n",
    );
    write(&root, "insurance/latin.md", b"# Caf\xe9\n");
    for args in [&["--type", "insurance"][..], &["submarine"]] {
        let out = find(&root, args);
        assert_eq!(out.code, 2, "{}", out.stdout);
        let last: Vec<&str> = out.stdout.lines().rev().take(2).collect();
        assert!(
            last[1].starts_with("Not read: insurance/bad.md:"),
            "{last:?}"
        );
        assert!(last[1].ends_with("Repair the line, then run again."));
        assert_eq!(
            last[0],
            "Not read: insurance/latin.md: not UTF-8. Save it as UTF-8."
        );
    }
    let json = answer(&root, &["--type", "insurance"], 2);
    assert_eq!(json["matched"], json!(5));
    assert_eq!(json["not_read"][0]["path"], json!("insurance/bad.md"));
    assert_eq!(json["not_read"][0]["cause"], json!("broken-labels"));
    assert_eq!(json["not_read"][1]["line"], Value::Null);
}

#[test]
fn find_10_and_g16_a_value_that_cannot_be_compared_is_named() {
    let root = collection("10-values");
    add(&root, "a.md", "insurance", "A", "ends: 2027-02-30", "");
    add(&root, "b.md", "insurance", "B", "ends: 2027-02-28", "");
    add(&root, "c.md", "bill", "C", "ends: soon\namount: 10 USD", "");
    add(&root, "d.md", "bill", "D", "amount: 74.30", "");
    let out = find(
        &root,
        &["--type", "insurance", "--ends-before", "2027-06-01"],
    );
    assert_eq!(out.code, 2);
    assert_eq!(
        out.stdout.lines().collect::<Vec<_>>(),
        [
            "1 of 2 documents of the type insurance match, 1 shown.",
            "B | ends 2027-02-28 | b.md",
            // The bill is no insurance, so its date does not matter here.
            "Not compared: a.md:5: ends \"2027-02-30\" is not a date. Write a real day as \
             YYYY-MM-DD.",
        ]
    );
    let json = answer(&root, &["--where", "amount=74.3"], 2);
    assert_eq!(paths(&json), ["d.md"]);
    assert_eq!(json["not_compared"][0]["cause"], json!("not-a-number"));
    assert_eq!(json["not_compared"][0]["line"], json!(6));
}

#[test]
fn find_17_papers_in_the_inbox_are_only_counted() {
    let root = insurances("17");
    write(&root, "inbox/letter.md", "# Car insurance\n");
    write(&root, "inbox/scan-0390.pdf", "paper");
    let line = "2 files are not labelled yet and are not in this answer.";
    let answered = lines(&root, &["--type", "insurance"]);
    assert_eq!(answered.last().unwrap(), line);
    assert!(!answered.join("\n").contains("inbox/"), "{answered:?}");
    let json = answer(&root, &["--type", "insurance"], 0);
    assert_eq!(json["left_out"]["not_labelled"], json!(2));
}

#[test]
fn find_11_documents_without_labels_are_counted() {
    let root = insurances("11");
    write(&root, "plain.md", "# Car park\n");
    write(&root, "half.md", "---\ntitle: Car wash\ntags: [car]\n---\n");
    // Needs no labels.
    write(&root, "README.md", "# Papers\n");
    let line = "2 files are not labelled yet and are not in this answer.";
    for args in [&["--type", "insurance"][..], &["--where", "tags=car"]] {
        assert_eq!(lines(&root, args).last().unwrap(), line, "{args:?}");
    }
    let json = answer(&root, &["--type", "insurance"], 0);
    assert_eq!(json["left_out"]["not_labelled"], json!(2));
    // A question by words searches them.
    let by_words = lines(&root, &["park"]);
    assert_eq!(by_words[0], "1 of 8 documents match \"park\", 1 shown.");
    assert_eq!(by_words[1..], ["Car park | plain.md:1: # Car park"]);
    // Not when it also asks for a label.
    assert_eq!(
        lines(&root, &["park", "--type", "insurance"])
            .last()
            .unwrap(),
        line
    );
}

// A document that has ended is left out only when the question asks for `ends`
// before a day after today. It cannot be left out in general: the question
// project-4 needs a quote that ended on 2026-03-27, and its call has no --all.
#[test]
fn find_13_what_has_ended_is_named_apart() {
    let root = insurances("13");
    let ends_before = |day| ["--type", "insurance", "--ends-before", day];
    let json = answer(&root, &ends_before("2027-06-01"), 0);
    assert_eq!(json["matched"], json!(3));
    assert_eq!(json["left_out"]["ended"], json!(1));

    let all = [&ends_before("2027-06-01")[..], &["--all"]].concat();
    let json = answer(&root, &all, 0);
    assert_eq!(json["matched"], json!(4));
    assert_eq!(json["left_out"]["ended"], json!(0));

    // Before today, or before tomorrow, which is after today.
    for (condition, ended) in [
        ("ends<2026-12-24", 0),
        ("ends<2026-12-25", 1),
        ("ends<=2026-12-23", 0),
        ("ends<=2026-12-24", 1),
        ("ends=2026-03-31", 0),
    ] {
        let json = answer(&root, &["--where", condition], 0);
        assert_eq!(json["left_out"]["ended"], json!(ended), "{condition}");
        assert_eq!(json["matched"], json!(1 - ended), "{condition}");
    }
    // Not asked for an end at all.
    let json = answer(&root, &["--type", "insurance"], 0);
    assert_eq!(json["matched"], json!(5));
}

#[test]
fn find_13_a_plan_that_still_runs_has_not_ended() {
    let root = collection("13-plans");
    for progress in ["open", "active", "done"] {
        let labels = format!("progress: {progress}\nends: 2026-06-30");
        add(&root, &format!("{progress}.md"), "plan", "A", &labels, "");
    }
    // The last day itself still counts.
    add(&root, "today.md", "insurance", "A", "ends: 2026-12-24", "");
    let json = answer(&root, &["--ends-before", "2027-06-01"], 0);
    assert_eq!(paths(&json), ["active.md", "open.md", "today.md"]);
    assert_eq!(json["left_out"]["ended"], json!(1));
}

#[test]
fn find_15_checked_before_a_day_or_never() {
    let root = collection("15");
    for (file, day) in [
        ("a", "2025-01-01"),
        ("b", "2025-06-01"),
        ("c", "2026-06-01"),
    ] {
        let labels = format!("last_reviewed: {day}");
        add(&root, &format!("{file}.md"), "guide", "A", &labels, "");
    }
    add(&root, "d.md", "guide", "A", "", "");
    add(&root, "e.md", "guide", "A", "last_reviewed:", "");
    let before = ["--where", "last_reviewed<2026-01-01"];
    assert_eq!(paths(&answer(&root, &before, 0)), ["a.md", "b.md"]);
    let args = [&before[..], &["--or-missing"]].concat();
    let shown = lines(&root, &args);
    assert_eq!(
        shown[0],
        "4 of 5 documents match (2 with last_reviewed, 2 without), 4 shown."
    );
    assert_eq!(shown[3], "A | no last_reviewed | d.md");
    let short = ["--last-reviewed-before", "2026-01-01", "--or-missing"];
    assert_eq!(lines(&root, &short), shown);
    assert_eq!(
        paths(&answer(&root, &["--missing", "last_reviewed"], 0)),
        ["d.md", "e.md"]
    );
    for wrong in [
        &["--or-missing"][..],
        &["--where", "ends<2026-01-01", "--all", "--or-missing"],
    ] {
        assert!(refused(&root, wrong).contains("right after a --where"));
    }
}

#[test]
fn find_16_a_condition_without_quotes() {
    let root = insurances("16");
    let message = refused(&root, &["--where", "ends"]);
    assert!(
        message.starts_with(
            "lore: No comparison. Put the whole in quotes: --where 'ends>2027-01-01'\n"
        ),
        "{message}"
    );
}

#[test]
fn labels_are_compared_by_their_form() {
    let root = collection("forms");
    add(
        &root,
        "a/a.md",
        "bill",
        "A",
        "amount: 74.30\nprovider: \"Bäcker Example\"\nperson: [me, child]\nabout: /b.md",
        "",
    );
    add(&root, "b.md", "plan", "B", "progress: done", "");
    let one = |condition: &str| {
        let json = answer(&root, &["--where", condition], 0);
        paths(&json).join(" ")
    };
    for (condition, found) in [
        ("amount=74.3", "a/a.md"),
        ("amount>9", "a/a.md"),
        ("amount<9", ""),
        ("provider=baecker example", "a/a.md"),
        ("provider=example", ""),
        ("person=child", "a/a.md"),
        ("person=chi", ""),
        ("about=/b.md", "a/a.md"),
        ("about=b.md", "a/a.md"),
        ("about.progress=done", "a/a.md"),
        ("about.progress=open", ""),
        ("type=plan", "b.md"),
    ] {
        assert_eq!(one(condition), found, "{condition}");
    }
    let json = answer(&root, &["--missing", "about.progress"], 0);
    assert_eq!(paths(&json), ["b.md"]);
    assert_eq!(
        answer(&root, &["--type", "bill"], 0)["results"][0]["labels"]["person"],
        json!(["me", "child"])
    );
}

#[test]
fn a_label_that_leads_to_no_document_is_named() {
    let root = collection("nowhere");
    add(&root, "a.md", "guide", "A", "about: /gone.md", "");
    add(&root, "b.md", "bill", "B", "about: /gone.md", "");
    let out = find(&root, &["--type=guide", "--where=about.progress=done"]);
    assert_eq!(out.code, 2);
    assert_eq!(
        out.stdout,
        "0 of 1 document of the type guide match.\nNot compared: a.md:5: about leads to no \
         document that could be read. Run lore check.\n"
    );
}

#[test]
fn g17_a_label_that_leads_out_of_the_collection_is_named() {
    let root = collection("g17");
    add(&root, "a.md", "guide", "A", "about: ../a.md", "");
    add(&root, "b.md", "guide", "B", "about: /a.md", "");
    let fault = "Not compared: a.md:5: about leads out of the collection. Write a path inside it.";
    for (condition, first) in [
        ("about=/a.md", "1 of 2 documents match, 1 shown."),
        ("about.title=A", "1 of 2 documents match, 1 shown."),
    ] {
        let out = find(&root, &["--where", condition]);
        assert_eq!(out.code, 2, "{condition}");
        let lines: Vec<&str> = out.stdout.lines().collect();
        assert_eq!(lines[0], first, "{condition}");
        assert!(lines[1].starts_with("B | "), "{lines:?}");
        assert_eq!(lines[2..], [fault], "{condition}");
    }
    let json = answer(&root, &["--where", "about=/a.md"], 2);
    assert_eq!(json["not_compared"][0]["cause"], json!("path-outside"));
    assert_eq!(
        refused(&root, &["--where", "about=../a.md"]),
        "lore: --where about=../a.md: the path leaves the collection. Write one inside it.\n"
    );
}

#[test]
fn find_10_and_g16_a_value_that_holds_does_not_hide_a_bad_one() {
    let root = collection("10-both");
    add(
        &root,
        "good.md",
        "insurance",
        "Good",
        "ends: 2027-03-31",
        "",
    );
    add(&root, "bad.md", "insurance", "Bad", "ends: 2027-02-30", "");
    add(
        &root,
        "gone.md",
        "guide",
        "G",
        "about: [/good.md, /no.md]",
        "",
    );
    add(
        &root,
        "a.md",
        "guide",
        "A",
        "about: [/good.md, /bad.md]",
        "",
    );
    add(
        &root,
        "b.md",
        "guide",
        "B",
        "about: [/bad.md, /good.md]",
        "",
    );
    let out = find(&root, &["--type=guide", "--where=about.ends<2027-06-01"]);
    assert_eq!(out.code, 2);
    assert_eq!(
        out.stdout.lines().collect::<Vec<_>>(),
        [
            "3 of 3 documents of the type guide match, 3 shown.",
            "A | about.ends 2027-03-31, 2027-02-30 | a.md",
            "B | about.ends 2027-02-30, 2027-03-31 | b.md",
            "G | about.ends 2027-03-31 | gone.md",
            // Two documents lead to it; it is named once.
            "Not compared: bad.md:5: ends \"2027-02-30\" is not a date. Write a real day as \
             YYYY-MM-DD.",
            "Not compared: gone.md:5: about leads to no document that could be read. Run lore \
             check.",
        ]
    );
    // Another condition that rules the document out makes its date
    // unimportant.
    let args = ["--where=about.ends<2027-06-01", "--where=title=Other"];
    let json = answer(&root, &args, 0);
    assert_eq!(json["matched"], json!(0));
}

#[test]
fn a_very_long_word_does_not_stop_the_search() {
    let root = collection("long-word");
    let umlauts = "\u{e4}".repeat(100_000);
    let near = "a".repeat(1_000_000);
    add(&root, "a.md", "guide", "A", "", &umlauts);
    add(&root, "b.md", "guide", "B", "", &near);
    let started = Instant::now();
    let spelled = "ae".repeat(60);
    assert_eq!(paths(&answer(&root, &[&spelled], 0)), ["a.md"]);
    let almost = format!("{}b", "a".repeat(119));
    assert_eq!(answer(&root, &[&almost], 0)["matched"], json!(0));
    let elapsed = started.elapsed();
    assert!(elapsed < Duration::from_secs(20), "took {elapsed:?}");
    // Linux takes one argument of at most 128 KiB: this one has 120 000 bytes.
    let longest = "\u{e4}".repeat(60_000);
    let message = refused(&root, &[&longest]);
    assert!(message.contains("more than 120 letters"), "{message}");
}

#[test]
fn g4_and_g5_a_wrong_call_ends_with_2_and_the_next_step() {
    let root = insurances("g5");
    for (args, message) in [
        (
            &[][..],
            "Nothing asked. Give words, --type, --where or --missing.",
        ),
        (&["?!"], "holds no word"),
        (&["--owner", "me"], "unknown option `--owner`"),
        (&["--type"], "--type needs a value"),
        (&["--all=yes", "a"], "unknown option `--all=yes`"),
        (&["a", "--format", "xml"], "is not text or json"),
        (&["--where", "ends="], "use --missing ends"),
    ] {
        let said = refused(&root, args);
        assert!(said.contains(message), "{args:?}: {said}");
    }
}

#[test]
fn without_a_collection_the_next_step_is_lore_init() {
    // The search stops at the home folder.
    let home = scratch("find-no-collection").canonicalize().unwrap();
    write(&home, "notes/a.md", "# A\n");
    let run = |args: &[&str]| {
        let mut cmd = std::process::Command::new(env!("CARGO_BIN_EXE_lore"));
        cmd.args(["find", "a"])
            .args(args)
            .current_dir(home.join("notes"))
            .env("HOME", &home);
        let out = common::run_lore(&mut cmd);
        assert_eq!((out.status.code(), out.stdout.len()), (Some(2), 0));
        String::from_utf8(out.stderr).unwrap()
    };
    let message = run(&[]);
    assert!(message.contains("lore init"), "{message}");
    let hidden = run(&["--hide-paths"]);
    assert!(hidden.contains("lore init"), "{hidden}");
    assert!(!hidden.contains("find-no-collection"), "{hidden}");
}

#[cfg(unix)]
#[test]
fn g14_a_link_out_of_the_collection_is_named_once() {
    let base = scratch("find-g14");
    let root = base.join("docs");
    write(&base, "outside/car.md", "# Car\n");
    write(&root, "lore.yaml", SETTINGS);
    add(&root, "a.md", "guide", "Car", "", "");
    std::os::unix::fs::symlink(base.join("outside"), root.join("shared")).unwrap();
    assert_eq!(
        lines(&root, &["car"]),
        [
            "1 of 1 document match \"car\", 1 shown.",
            "Car | a.md:3: title: Car",
            "shared: a link that leaves the collection. Not read.",
        ]
    );
    assert_eq!(
        answer(&root, &["car"], 0)["links_outside"],
        json!(["shared"])
    );
}

#[test]
fn g18_words_behind_two_dashes_are_no_options() {
    let root = collection("g18");
    add(&root, "a.md", "guide", "All of it", "", "");
    let json = answer(&root, &["--format", "json", "a"], 0);
    assert_eq!(json["matched"], json!(1));
    let out = find(&root, &["--", "--all"]);
    assert!(
        out.stdout.starts_with("1 of 1 document match \"all\""),
        "{}",
        out.stdout
    );
}

#[test]
fn g29_json_holds_what_the_text_says() {
    let root = insurances("g29");
    write(&root, "insurance/bad.md", "---\ntype: insurance\n");
    write(&root, "plain.md", "text\n");
    let args = ["--type", "insurance", "--ends-before", "2027-06-01"];
    let args = [&args[..], &["--limit", "1"]].concat();
    let json = answer(&root, &args, 2);
    assert_eq!(
        json,
        json!({
            "schema": "lore-find/v1",
            "as_of": TODAY,
            "paths": "revealed",
            "types": ["insurance"],
            "words": [],
            "searched": 4,
            "matched": 3,
            "shown": 1,
            "left_out": {"replaced": 0, "ended": 1, "not_labelled": 1},
            "not_read": [{
                "path": "insurance/bad.md",
                "line": 1,
                "cause": "broken-labels",
                "reason": "the labels have no end. Put a line --- below the last one.",
            }],
            "not_compared": [],
            "links_outside": [],
            "results": [{
                "path": "insurance/car.md",
                "title": "Car insurance",
                "type": "insurance",
                "labels": {
                    "type": "insurance",
                    "title": "Car insurance",
                    "date": "2026-01-01",
                    "ends": "2027-03-31",
                },
                "asked": {"ends": ["2027-03-31"]},
            }],
        })
    );
    let text = find(&root, &args);
    assert_eq!(text.code, 2);
    assert_eq!(
        text.stdout.lines().collect::<Vec<_>>(),
        [
            "3 of 4 documents of the type insurance match, 1 shown. All with --limit 3. 1 has \
             ended already.",
            "Car insurance | ends 2027-03-31 | insurance/car.md",
            "1 has ended already. Show it with --all.",
            "1 file is not labelled yet and is not in this answer.",
            "Not read: insurance/bad.md:1: the labels have no end. Put a line --- below the last \
             one.",
        ]
    );
}

#[test]
fn paths_are_hidden_when_asked() {
    let root = collection("hide-paths");
    add(
        &root,
        "cellar/a.md",
        "guide",
        "A",
        "about: /cellar/b.md\nreplaced_by: /cellar/b.md",
        "",
    );
    write(&root, "cellar/bad.md", "---\ntype: guide\n");
    write(&root, "cellar/cellar-name.md", "text\n");
    for args in [
        &["--where", "about=/cellar/b.md", "--all"][..],
        &["text"],
        &["--type", "guide", "--all"],
    ] {
        for format in ["text", "json"] {
            let args = [args, &["--hide-paths", "--format", format]].concat();
            let out = find(&root, &args);
            assert_eq!(out.code, 2, "{}", out.stderr);
            assert!(!out.stdout.contains("cellar"), "{args:?}: {}", out.stdout);
            assert!(out.stdout.contains("path#"), "{args:?}: {}", out.stdout);
        }
    }
}

#[test]
fn an_absolute_path_in_a_value_is_hidden_when_asked() {
    let root = collection("hide-values");
    let path = "/Users/example/My Papers/secret.md";
    add(
        &root,
        "a.md",
        "bill",
        &format!("\"Bill in {path}\""),
        &format!(
            "ends: \"{path}\"\namount: \"{path}\"\nprovider: \"{path}\"\nperson: \"{path}\"\n\
             tags: [\"{path}\"]\nabout: \"{path}\"\nresource: papers/secret.pdf"
        ),
        &format!("A pump, see {path}"),
    );
    let person = format!("person={path}");
    let about = format!("about={path}");
    let ends = format!("ends<{path}");
    let progress = format!("progress={path}");
    for args in [
        &["--ends-before", "2027-06-01"][..],
        &["--where", "amount>1"],
        &["--where", &person],
        &["--where", &about],
        &["--where", &ends],
        &["--ends-before", path],
        &["--where", &progress],
        &["--type", path],
        &["--missing", path],
        &["--type", "bill"],
        &["pump"],
        // Found in the title and in the name of the file.
        &["bill"],
        &["papers"],
    ] {
        for format in ["text", "json"] {
            let args = [args, &["--hide-paths", "--format", format]].concat();
            let out = find(&root, &args);
            let said = format!("{}{}", out.stdout, out.stderr);
            for part in ["Users", "example", "My Papers", "secret"] {
                assert!(!said.contains(part), "{args:?}: {said}");
            }
            assert!(said.contains("path#"), "{args:?}: {said}");
        }
    }
    // Without the option the value stands there as it was written.
    let out = find(&root, &["--ends-before", "2027-06-01"]);
    assert_eq!(out.code, 2);
    assert!(out
        .stdout
        .contains(&format!("ends \"{path}\" is not a date")));
}

#[test]
fn an_absolute_path_in_a_wrong_call_is_hidden_when_asked() {
    let root = collection("hide-calls");
    let path = "/Users/example/My Papers/bill.md";
    let with = |text: &str| text.replace("PATH", path);
    for call in [
        &["--where", "PATH"][..],
        &["--where", "=PATH"],
        &["--where", "PATH="],
        &["--where", "ends==PATH"],
        &["--as-of", "PATH"],
        &["--limit", "PATH"],
        &["--format", "PATH"],
        &["--PATH"],
        &["--PATH-before"],
        &["//PATH/.."],
    ] {
        let call: Vec<String> = call.iter().map(|text| with(text)).collect();
        let call: Vec<&str> = call.iter().map(String::as_str).collect();
        // The option may stand behind the fault or before it.
        for args in [
            [&call[..], &["--hide-paths"]].concat(),
            [&["--hide-paths"], &call[..]].concat(),
        ] {
            let out = find(&root, &args);
            let said = format!("{}{}", out.stdout, out.stderr);
            for part in ["Users", "example", "My Papers", "bill"] {
                assert!(!said.contains(part), "{args:?}: {said}");
            }
            assert!(said.contains("path#"), "{args:?}: {said}");
        }
    }
    // Without the option the call stands there as it was typed.
    assert!(refused(&root, &["--where", path]).contains(path));
}

#[test]
fn an_absolute_path_among_the_words_is_hidden_when_asked() {
    let root = collection("hide-words");
    let text = "The pump of the example bill.";
    add(&root, "a.md", "guide", "A", "", text);
    let args = ["pump", "/Users/example/My Papers/bill.md"];
    let hidden = [&args[..], &["--hide-paths"]].concat();
    let shown = lines(&root, &hidden);
    let words = shown[0].strip_prefix("1 of 1 document match \"pump path#");
    let words = words.unwrap_or_else(|| panic!("{shown:?}"));
    // The path counts with all its words, although none of them is shown.
    assert!(
        words.ends_with("\" (0 with all words, 1 with some), 1 shown."),
        "{shown:?}"
    );
    let json = answer(&root, &hidden, 0);
    let words = json["words"].as_array().unwrap();
    assert_eq!((words.len(), &words[0]), (2, &json!("pump")));
    assert!(words[1].as_str().unwrap().starts_with("path#"), "{json}");
    assert!(!json.to_string().contains("Users"), "{json}");

    let shown = lines(&root, &args);
    let all = "1 of 1 document match \"pump Users example My Papers bill.md\"";
    assert!(shown[0].starts_with(all), "{shown:?}");

    // The first folder of a path may begin with a blank.
    let blank = ["pump", "/ Shared Papers/bill.md", "--hide-paths"];
    for text in [
        lines(&root, &blank).join("\n"),
        answer(&root, &blank, 0).to_string(),
    ] {
        assert!(text.contains("path#"), "{text}");
        assert!(!text.contains("Shared"), "{text}");
    }
}

#[test]
fn a_relative_path_in_the_shown_label_is_hidden_when_asked() {
    let root = collection("hide-resource");
    add(
        &root,
        "a.md",
        "bill",
        "A",
        "resource: papers/policy.pdf",
        "",
    );
    let shown = lines(&root, &["policy", "--hide-paths"]);
    assert!(shown[1].contains(":5: resource: path#"), "{shown:?}");
    assert!(!shown[1].contains("policy"), "{shown:?}");
}

#[test]
fn the_help_names_the_limits() {
    let out = lore(["find", "--help"]);
    assert_eq!(out.code, 0);
    for part in [
        "private values too",
        "The text inside a PDF or another file is not searched.",
        "--or-missing",
        "--hide-paths",
    ] {
        assert!(out.stdout.contains(part), "{part}");
    }
}

#[test]
fn two_thousand_documents_in_under_two_seconds_and_the_same_bytes_twice() {
    let root = collection("speed");
    for i in 0..2_000 {
        let mut text = format!("# Document {i}\n\n");
        for part in 0..8 {
            let _ = writeln!(
                text,
                "## Part {part}\n\nThe pump of station {i} moves water through part {part} and \
                 stops when the tank is full.\n"
            );
        }
        if i % 500 == 0 {
            text.push_str("A flood came.\n");
        }
        let path = format!("area-{:02}/doc-{i:04}.md", i % 20);
        add(&root, &path, "guide", &format!("Station {i}"), "", &text);
    }
    let before = snapshot(&root);
    let args = ["flood tank", "--type", "guide", "--format", "json"];
    let warm = find(&root, &args);
    let started = Instant::now();
    let timed = find(&root, &args);
    let elapsed = started.elapsed();
    eprintln!("lore find in 2,000 documents: {elapsed:?}");
    assert_eq!((warm.code, timed.code), (0, 0), "{}", warm.stderr);
    assert!(warm.stdout_bytes == timed.stdout_bytes, "two runs differ");
    let json: Value = serde_json::from_str(&timed.stdout).unwrap();
    assert_eq!(json["matched"], json!(2_000));
    assert_eq!(json["with_all_words"], json!(4));
    assert!(elapsed < Duration::from_secs(2), "took {elapsed:?}");
    assert!(before == snapshot(&root), "find changed a file");
}

#[test]
fn find_2_compound_terms_match_whole_first_and_pieces_after() {
    let guide = |title: &str, body: &str| {
        format!("---\ntype: guide\ntitle: {title}\ndate: 2026-12-01\n---\n\n# {title}\n\n{body}")
    };
    let root = scratch("find-compound");
    write(&root, "lore.yaml", SETTINGS);
    write(
        &root,
        "guides/whole-versions.md",
        guide("Release plan", "Ships 4.3.0, 4.4.0, and 4.5.0 together.\n"),
    );
    write(
        &root,
        "guides/one-version.md",
        guide("Patch notes", "Only 4.3.0 is mentioned here.\n"),
    );
    write(
        &root,
        "guides/pieces-only.md",
        guide("Numbers", "Step 4 has 3 items and 0 errors in 5 tries.\n"),
    );
    write(
        &root,
        "guides/noise.md",
        guide("Single piece", "Just 0 items here.\n"),
    );
    write(
        &root,
        "guides/unrelated.md",
        guide("Unrelated", "Nothing relevant here.\n"),
    );
    let out = find(&root, &["4.3.0", "4.4.0", "4.5.0"]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    let json: Value =
        serde_json::from_str(&find(&root, &["4.3.0", "4.4.0", "4.5.0", "--format", "json"]).stdout)
            .unwrap();
    let paths: Vec<&str> = json["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["path"].as_str().unwrap())
        .collect();
    assert_eq!(
        paths,
        vec![
            "guides/whole-versions.md",
            "guides/one-version.md",
            "guides/pieces-only.md",
            "guides/noise.md",
        ],
        "{}",
        out.stdout
    );
    assert_eq!(json["with_all_words"], json!(1), "{}", out.stdout);
    assert!(
        out.stdout
            .contains("match \"4.3.0 4.4.0 4.5.0\" (1 with all words, 3 with some)"),
        "{}",
        out.stdout
    );

    // Hyphenated term `release-plz`: whole first, both pieces second, single piece third.
    let hyph_root = scratch("find-compound-hyphen");
    write(&hyph_root, "lore.yaml", SETTINGS);
    write(
        &hyph_root,
        "guides/has-release-plz.md",
        guide("Tooling", "We adopt release-plz for releases.\n"),
    );
    write(
        &hyph_root,
        "guides/has-pieces.md",
        guide("Notes", "The release note says plz check.\n"),
    );
    write(
        &hyph_root,
        "guides/only-release.md",
        guide("Release", "A release without the other word.\n"),
    );
    write(
        &hyph_root,
        "guides/unrelated.md",
        guide("Unrelated", "Nothing relevant here.\n"),
    );
    let hyph = find(&hyph_root, &["release-plz", "--format", "json"]);
    let hj: Value = serde_json::from_str(&hyph.stdout).unwrap();
    let hpaths: Vec<&str> = hj["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["path"].as_str().unwrap())
        .collect();
    assert_eq!(
        hpaths,
        vec![
            "guides/has-release-plz.md",
            "guides/has-pieces.md",
            "guides/only-release.md",
        ]
    );
    assert_eq!(hj["with_all_words"], json!(1));
}

#[test]
fn find_2_version_inside_longer_number_or_word_is_not_full_match() {
    let guide = |title: &str, body: &str| {
        format!("---\ntype: guide\ntitle: {title}\ndate: 2026-12-01\n---\n\n# {title}\n\n{body}")
    };
    let root = scratch("find-version-boundary");
    write(&root, "lore.yaml", SETTINGS);
    write(
        &root,
        "guides/longer-before.md",
        guide("Release 14.3.0", "Notes for fourteen.\n"),
    );
    write(
        &root,
        "guides/longer-after.md",
        guide("Build 4.3.01", "Notes for zero-one.\n"),
    );
    write(
        &root,
        "guides/letter-before.md",
        guide("Notes v4.3.0", "Prefixed with letter v.\n"),
    );
    write(
        &root,
        "guides/exact-body.md",
        guide("Changelog", "Shipped 4.3.0 today.\n"),
    );
    let out = find(&root, &["4.3.0", "--format", "json"]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    let json: Value = serde_json::from_str(&out.stdout).unwrap();
    let paths: Vec<&str> = json["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["path"].as_str().unwrap())
        .collect();
    assert_eq!(
        paths.first().copied(),
        Some("guides/exact-body.md"),
        "exact body match must rank ahead of 14.3.0/4.3.01/v4.3.0 titles: {paths:?}"
    );
    assert_eq!(json["with_all_words"], json!(1), "{}", out.stdout);
}

#[test]
fn find_2_quoted_phrase_matches_exact_sequence() {
    let guide = |title: &str, body: &str| {
        format!("---\ntype: guide\ntitle: {title}\ndate: 2026-12-01\n---\n\n# {title}\n\n{body}")
    };
    let root = scratch("find-phrase");
    write(&root, "lore.yaml", SETTINGS);
    write(
        &root,
        "guides/exact.md",
        guide("Exact", "We keep a clean checkout always.\n"),
    );
    write(
        &root,
        "guides/apart.md",
        guide("Apart", "We keep a clean and tidy checkout always.\n"),
    );
    write(
        &root,
        "guides/reversed.md",
        guide("Reversed", "A checkout that is clean.\n"),
    );
    let out = find(&root, &["\"clean checkout\"", "--format", "json"]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    let json: Value = serde_json::from_str(&out.stdout).unwrap();
    let paths: Vec<&str> = json["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["path"].as_str().unwrap())
        .collect();
    assert_eq!(paths, vec!["guides/exact.md"]);
    assert_eq!(json["with_all_words"], json!(1));
}
