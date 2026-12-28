//! `lore due`, case by case. The numbers in the names are those of the list
//! of cases.

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::{copy_tree, lore, scratch, snapshot, write, Output};
use lore_core::Date;
use serde_json::{json, Value};

const TODAY: &str = "2026-12-24";

const AS_OF: &str = "as of 24 Dec 2026";

/// Runs `lore due` in the collection at `root`, as of [`TODAY`].
fn due(root: &Path, args: &[&str]) -> Output {
    let root = root.to_str().unwrap();
    let mut all = vec!["due", "--as-of", TODAY, "--folder", root];
    all.extend(args);
    lore(all)
}

/// Asserts that a run ends with `code` and prints the lines `expected` and no
/// others behind the day that counts as today.
fn assert_prints(root: &Path, args: &[&str], code: i32, expected: &[&str]) {
    let out = due(root, args);
    let lines: Vec<&str> = out.stdout.lines().collect();
    assert_eq!(lines, [&[AS_OF], expected].concat(), "{args:?}");
    assert_eq!((out.code, out.stderr.as_str()), (code, ""), "{args:?}");
}

/// The JSON answer of a run that ends with `code`.
fn answer(root: &Path, args: &[&str], code: i32) -> Value {
    let out = due(root, &[args, &["--format", "json"]].concat());
    assert_eq!(out.code, code, "{args:?}: {}{}", out.stderr, out.stdout);
    serde_json::from_str(&out.stdout).unwrap()
}

/// What a refused call says; nothing else may be printed.
fn refused(root: &Path, args: &[&str]) -> String {
    let out = due(root, args);
    assert_eq!((out.code, out.stdout.as_str()), (2, ""), "{args:?}");
    out.stderr
}

const SETTINGS: &str = "\
labels:
  type: {form: word}
  title: {form: text}
  date: {form: date}
  status: {form: word}
  progress: {form: word, words: {open: To do., active: Under way., done: Finished., dropped: Given up.}}
  due: {form: date}
  ends: {form: date}
  cancel_by: {form: date}
  return_by: {form: date}
  last_reviewed: {form: date}
  replaced_by: {form: path}
always_optional: [status, progress, replaced_by]
types:
  insurance: {optional: [ends, cancel_by]}
  bill: {optional: [due]}
  plan: {optional: [ends]}
  guide: {optional: [last_reviewed], max_age_days: 365}
  loan: {optional: [ends, return_by], due_labels: [return_by]}
  note: {}
";

/// A fresh collection with [`SETTINGS`] and `documents`: path, type, title
/// and the labels behind them.
fn collection(name: &str, documents: &[(&str, &str, &str, &str)]) -> PathBuf {
    let root = scratch(&format!("due-{name}"));
    write(&root, "lore.yaml", SETTINGS);
    for (path, doc_type, title, labels) in documents {
        let labels = format!("type: {doc_type}\ntitle: {title}\ndate: 2026-01-01\n{labels}");
        write(&root, path, format!("---\n{labels}\n---\n\nText.\n"));
    }
    root
}

/// The car insurance of the cases.
const CAR: (&str, &str, &str, &str) = (
    "insurance/car.md",
    "insurance",
    "Car insurance",
    "ends: 2027-03-31\ncancel_by: 2027-02-28",
);

fn bill(due: &'static str) -> (&'static str, &'static str, &'static str, &'static str) {
    ("bills/water.md", "bill", "Water for October", due)
}

#[test]
fn due_1_a_line_for_each_date_the_nearest_first() {
    let root = collection(
        "1",
        &[
            CAR,
            (
                "bills/2026-12-08-electricity.md",
                "bill",
                "Electricity for November",
                "progress: open\ndue: 2026-12-29",
            ),
            ("bills/a.md", "bill", "Heating", "due: 2027-01-05"),
            // One day more than was asked.
            ("bills/late.md", "bill", "Late", "due: 2027-03-25"),
            // The first day and the last day belong to the answer.
            ("bills/last.md", "bill", "Last", "due: 2027-03-24"),
            ("bills/today.md", "bill", "Today", "due: 2026-12-24"),
        ],
    );
    let expected = [
        "Today: pay by 24 Dec 2026 (bills/today.md)",
        "Electricity for November: pay by 29 Dec 2026 (bills/2026-12-08-electricity.md)",
        "Heating: pay by 5 Jan 2027 (bills/a.md)",
        "Car insurance: cancel by 28 Feb 2027 (insurance/car.md)",
        "Last: pay by 24 Mar 2027 (bills/last.md)",
    ];
    let before = snapshot(&root);
    assert_prints(&root, &["--within", "90d"], 0, &expected);
    // The same without the option.
    assert_prints(&root, &[], 0, &expected);
    assert!(before == snapshot(&root), "due changed a file");
}

#[test]
fn due_2_nothing_is_due() {
    let root = collection("2", &[CAR, ("notes/a.md", "note", "A", "")]);
    assert_prints(
        &root,
        &["--within", "30d"],
        0,
        &["Nothing due in the next 30 days. 1 document has dates."],
    );
    assert_prints(
        &root,
        &["--within", "1m"],
        0,
        &["Nothing due in the next month. 1 document has dates."],
    );
    let root = collection("2-none", &[("notes/a.md", "note", "A", "")]);
    assert_prints(
        &root,
        &[],
        0,
        &["Nothing due in the next 90 days. No document has a date that can come due."],
    );
    // That is so by default. A type may have the label date count.
    let settings = SETTINGS.replace("  note: {}", "  note: {due_labels: [date]}");
    write(&root, "lore.yaml", settings);
    let line = "overdue since 1 Jan 2026: A, date (notes/a.md)";
    assert_prints(&root, &[], 0, &[line]);
}

#[test]
fn due_3_what_is_overdue_stands_at_the_top() {
    let root = collection(
        "3",
        &[
            CAR,
            (
                "bills/2026-11-12-water.md",
                "bill",
                "Water for October",
                "progress: open\ndue: 2026-12-01",
            ),
            ("bills/old.md", "bill", "Old bill", "due: 2025-01-31"),
            (
                "guides/battery.md",
                "guide",
                "Replace the battery",
                "last_reviewed: 2025-05-03",
            ),
            (
                "plans/pond.md",
                "plan",
                "A pond",
                "progress: active\nends: 2026-12-15",
            ),
            // The chance to cancel is gone; the end is still to come.
            (
                "insurance/damage.md",
                "insurance",
                "Damage to others",
                "ends: 2026-12-31\ncancel_by: 2026-09-30",
            ),
        ],
    );
    assert_prints(
        &root,
        &[],
        0,
        &[
            "overdue since 31 Jan 2025: Old bill (bills/old.md)",
            "review overdue since 3 May 2026: Replace the battery (guides/battery.md)",
            "overdue since 1 Dec 2026: Water for October (bills/2026-11-12-water.md)",
            "overdue since 15 Dec 2026: A pond (plans/pond.md)",
            "Damage to others: ends 31 Dec 2026 (insurance/damage.md)",
            "Car insurance: cancel by 28 Feb 2027 (insurance/car.md)",
        ],
    );
}

#[test]
fn due_4_what_is_done_or_dropped_is_not_shown() {
    let root = collection(
        "4",
        &[
            (
                "bills/a.md",
                "bill",
                "Paid",
                "progress: done\ndue: 2026-12-29",
            ),
            (
                "bills/b.md",
                "bill",
                "Paid late",
                "progress: done\ndue: 2026-12-01",
            ),
            (
                "plans/c.md",
                "plan",
                "Given up",
                "progress: dropped\nends: 2027-01-31",
            ),
            (
                "guides/d.md",
                "guide",
                "No longer true",
                "status: deprecated\nlast_reviewed: 2025-01-01",
            ),
            (
                "guides/e.md",
                "guide",
                "True",
                "status: stable\nlast_reviewed: 2026-01-10",
            ),
        ],
    );
    let expected = ["True: review by 10 Jan 2027 (guides/e.md)"];
    assert_prints(&root, &[], 0, &expected);
    assert_prints(&root, &["--all"], 0, &expected);
}

#[test]
fn due_5_a_replaced_document_is_not_shown() {
    let successor = (
        "insurance/car-from-2028.md",
        "insurance",
        "New car insurance",
        "ends: 2028-03-31",
    );
    let replaced = |path, labels| (path, "insurance", "Car insurance", labels);
    let root = collection(
        "5",
        &[
            successor,
            replaced(
                "insurance/car.md",
                "ends: 2027-03-01\nreplaced_by: car-from-2028.md",
            ),
            // Its date would not be in the answer either way.
            replaced(
                "insurance/older.md",
                "ends: 2025-03-31\nreplaced_by: car.md",
            ),
        ],
    );
    assert_prints(
        &root,
        &[],
        0,
        &[
            "Nothing due in the next 90 days. 1 document has dates.",
            "insurance/car.md is replaced; car-from-2028.md counts.",
        ],
    );
}

#[test]
fn due_5_a_successor_that_is_no_document_hides_no_date() {
    let bill = |path, title, labels| (path, "bill", title, labels);
    let root = collection(
        "5-gone",
        &[
            bill("a.md", "A", "due: 2026-12-29\nreplaced_by: gone.md"),
            // A closed document with a date still names its missing successor;
            // one without a date needs none.
            bill(
                "c.md",
                "C",
                "due: 2026-12-31\nprogress: done\nreplaced_by: gone.md",
            ),
            bill("d.md", "D", "replaced_by: gone.md"),
        ],
    );
    assert_prints(
        &root,
        &[],
        2,
        &[
            "A: pay by 29 Dec 2026 (a.md)",
            "Not read: a.md:6: replaced_by gone.md leads to no file. \
             Correct the path, or remove the label.",
            "Not read: c.md:7: replaced_by gone.md leads to no file. \
             Correct the path, or remove the label.",
        ],
    );
    let answer = answer(&root, &[], 2);
    assert_eq!(answer["left_out"]["replaced"], json!([]));
    assert_eq!(answer["not_read"][0]["path"], json!("a.md"));
    assert_eq!(answer["not_read"][0]["cause"], json!("successor-not-found"));
    assert_eq!(answer["not_read"][1]["path"], json!("c.md"));
    assert_eq!(answer["not_read"][1]["cause"], json!("successor-not-found"));
}

#[test]
fn due_5_a_closed_dated_document_with_a_missing_successor_stops() {
    let bill = |path, title, labels| (path, "bill", title, labels);
    let root = collection(
        "5-closed-gone",
        &[
            bill(
                "a.md",
                "A",
                "due: 2027-01-15\nprogress: done\nreplaced_by: gone.md",
            ),
            bill(
                "b.md",
                "B",
                "due: 2027-01-20\nstatus: deprecated\nreplaced_by: gone.md",
            ),
            bill(
                "c.md",
                "C",
                "due: 2027-01-25\nprogress: done\nreplaced_by: {to: new.md}",
            ),
        ],
    );
    assert_prints(
        &root,
        &[],
        2,
        &[
            "No date found in the next 90 days, but not everything could be read. \
             No other date was found.",
            "Not read: a.md:7: replaced_by gone.md leads to no file. \
             Correct the path, or remove the label.",
            "Not read: b.md:7: replaced_by gone.md leads to no file. \
             Correct the path, or remove the label.",
            "Not read: c.md:7: replaced_by holds neither a value nor a list of values. \
             Write one of them.",
        ],
    );
    let answer = answer(&root, &[], 2);
    assert_eq!(answer["left_out"]["replaced"], json!([]));
    assert_eq!(answer["not_read"][0]["cause"], json!("successor-not-found"));
    assert_eq!(answer["not_read"][1]["cause"], json!("successor-not-found"));
    assert_eq!(answer["not_read"][2]["cause"], json!("not-a-value"));
}

#[test]
fn due_5_a_successor_name_with_a_hash_is_found() {
    let bill = |path, title, labels| (path, "bill", title, labels);
    let root = collection(
        "5-hash",
        &[
            bill(
                "bills/old.md",
                "Old",
                "due: 2027-01-15\nreplaced_by: renewal#draft.md",
            ),
            bill("bills/renewal#draft.md", "Renewal", "due: 2027-02-01"),
            bill(
                "bills/older.md",
                "Older",
                "due: 2027-01-10\nreplaced_by: /bills/next.md#top",
            ),
            bill("bills/next.md", "Next", "due: 2027-02-05"),
        ],
    );
    // The settings leave out "bills/renewal", but not "bills/renewal#draft.md".
    write(
        &root,
        "lore.yaml",
        format!("{SETTINGS}exclude: [bills/renewal]\n"),
    );
    assert_prints(
        &root,
        &[],
        0,
        &[
            "Renewal: pay by 1 Feb 2027 (bills/renewal#draft.md)",
            "Next: pay by 5 Feb 2027 (bills/next.md)",
            "bills/old.md is replaced; renewal#draft.md counts.",
            "bills/older.md is replaced; /bills/next.md#top counts.",
        ],
    );
}

#[test]
fn due_5_two_documents_that_replace_each_other_are_both_shown() {
    let bill = |path, title, labels| (path, "bill", title, labels);
    let root = collection(
        "5-circle",
        &[
            bill("a.md", "A", "due: 2027-01-10\nreplaced_by: b.md"),
            bill("b.md", "B", "due: 2027-01-20\nreplaced_by: a.md"),
            bill("self.md", "Self", "due: 2027-01-25\nreplaced_by: self.md"),
        ],
    );
    assert_prints(
        &root,
        &[],
        2,
        &[
            "A: pay by 10 Jan 2027 (a.md)",
            "B: pay by 20 Jan 2027 (b.md)",
            "Self: pay by 25 Jan 2027 (self.md)",
            "Not read: a.md:6: replaced_by b.md leads back to this document. \
             Remove the label from the one that counts.",
            "Not read: b.md:6: replaced_by a.md leads back to this document. \
             Remove the label from the one that counts.",
            "Not read: self.md:6: replaced_by self.md leads back to this document. \
             Remove the label from the one that counts.",
        ],
    );
    let answer = answer(&root, &[], 2);
    assert_eq!(answer["left_out"]["replaced"], json!([]));
    for i in 0..3 {
        assert_eq!(answer["not_read"][i]["cause"], json!("replacement-circle"));
    }
}

#[test]
fn due_5_a_closed_document_still_names_its_successor() {
    let bill = |path, labels| (path, "bill", "Water", labels);
    let root = collection(
        "5-closed",
        &[
            bill(
                "a.md",
                "due: 2027-01-15\nstatus: deprecated\nreplaced_by: new.md",
            ),
            bill(
                "b.md",
                "due: 2027-01-15\nprogress: done\nreplaced_by: new.md",
            ),
            bill("new.md", "due: 2027-01-20"),
        ],
    );
    assert_prints(
        &root,
        &[],
        0,
        &[
            "Water: pay by 20 Jan 2027 (new.md)",
            "a.md is replaced; new.md counts.",
            "b.md is replaced; new.md counts.",
        ],
    );
}

#[test]
fn due_5_a_pdf_or_internet_address_is_no_successor_of_a_bill() {
    let top = scratch("due-5-non-doc");
    let root = top.join("collection");
    write(&root, "lore.yaml", SETTINGS);
    for (path, title, labels) in [
        ("a.md", "PdfBill", "due: 2027-01-10\nreplaced_by: a.pdf"),
        (
            "b.md",
            "UrlBill",
            "due: 2027-01-15\nreplaced_by: https://example.com/new-bill",
        ),
        (
            "c.md",
            "ProtoBill",
            "due: 2027-01-20\nreplaced_by: //example.com/new-bill",
        ),
        (
            "d.md",
            "OutBill",
            "due: 2027-01-25\nreplaced_by: ../outside.md",
        ),
    ] {
        let labels = format!("type: bill\ntitle: {title}\ndate: 2026-01-01\n{labels}");
        write(&root, path, format!("---\n{labels}\n---\n\nText.\n"));
    }
    write(&root, "a.pdf", b"%PDF-1.4\n");
    write(&top, "outside.md", "# Outside\n");
    assert_prints(
        &root,
        &[],
        2,
        &[
            "PdfBill: pay by 10 Jan 2027 (a.md)",
            "UrlBill: pay by 15 Jan 2027 (b.md)",
            "ProtoBill: pay by 20 Jan 2027 (c.md)",
            "OutBill: pay by 25 Jan 2027 (d.md)",
            "Not read: a.md:6: replaced_by a.pdf names no document of this collection. \
             Correct the path, or remove the label.",
            "Not read: b.md:6: replaced_by https://example.com/new-bill names no document of this \
             collection. Correct the path, or remove the label.",
            "Not read: c.md:6: replaced_by //example.com/new-bill names no document of this \
             collection. Correct the path, or remove the label.",
            "Not read: d.md:6: replaced_by ../outside.md names no document of this collection. \
             Correct the path, or remove the label.",
        ],
    );
    let answer = answer(&root, &[], 2);
    assert_eq!(answer["left_out"]["replaced"], json!([]));
    for i in 0..4 {
        assert_eq!(answer["not_read"][i]["cause"], json!("successor-not-found"));
    }
    // `lore find` keeps its wider rule: an existing PDF or internet address
    // still counts as a successor there.
    let found = lore([
        "find",
        "--type",
        "bill",
        "--folder",
        root.to_str().unwrap(),
        "--as-of",
        TODAY,
        "--format",
        "json",
    ]);
    assert_eq!(found.code, 0, "{}{}", found.stderr, found.stdout);
    let parsed: Value = serde_json::from_str(&found.stdout).unwrap();
    assert_eq!(parsed["results"], json!([]));
    assert_eq!(parsed["left_out"]["replaced"], json!(4));
}

#[test]
fn due_6_two_dates_of_one_document_are_two_lines() {
    let root = collection("6", &[CAR]);
    assert_prints(
        &root,
        &["--within", "4m"],
        0,
        &[
            "Car insurance: cancel by 28 Feb 2027 (insurance/car.md)",
            "Car insurance: ends 31 Mar 2027 (insurance/car.md)",
        ],
    );
}

#[test]
fn due_7_a_time_that_is_not_understood_stops() {
    let root = collection("7", &[CAR]);
    for text in ["3 months", "90", "0d", "-1d", "3M", ""] {
        let said = refused(&root, &["--within", text]);
        let wanted = format!("lore: --within \"{text}\": write 90d, 12w or 3m.\n");
        assert!(said.starts_with(&wanted), "{said}");
    }
    let said = refused(&root, &["--within", "99999m"]);
    assert_eq!(
        said,
        "lore: --within \"99999m\" ends after the year 9999. Write a shorter time.\n"
    );
    // 12 weeks end on 18 March, 3 months on 24 March.
    let root = collection("7-units", &[bill("due: 2027-03-24")]);
    let line = "Water for October: pay by 24 Mar 2027 (bills/water.md)";
    assert_prints(&root, &["--within", "3m"], 0, &[line]);
    assert_prints(&root, &["--within=90d"], 0, &[line]);
    let nothing = "Nothing due in the next 12 weeks. 1 document has dates.";
    assert_prints(&root, &["--within", "12w"], 0, &[nothing]);
}

#[test]
fn due_8_g4_g5_and_g16_a_date_that_does_not_exist_is_named() {
    let root = collection(
        "8",
        &[
            CAR,
            (
                "insurance/home.md",
                "insurance",
                "Home",
                "ends: 2027-02-30\ncancel_by: 2027-01-31",
            ),
            (
                "bills/list.md",
                "bill",
                "Two",
                "due: [2027-01-15, 15 February]",
            ),
            ("bills/map.md", "bill", "Map", "due: {by: 2027-01-15}"),
            // Nobody has to act here any more.
            (
                "bills/paid.md",
                "bill",
                "Paid",
                "progress: done\ndue: 2027-02-31",
            ),
        ],
    );
    write(&root, "bills/broken.md", "---\ntype: bill\n");
    let unread = due(&root, &[]);
    let unread = unread
        .stdout
        .lines()
        .find(|l| l.contains("broken"))
        .unwrap();
    assert!(
        unread.starts_with("Not read: bills/broken.md:1: "),
        "{unread}"
    );
    assert_prints(
        &root,
        &[],
        2,
        &[
            "Two: pay by 15 Jan 2027 (bills/list.md)",
            "Home: cancel by 31 Jan 2027 (insurance/home.md)",
            "Car insurance: cancel by 28 Feb 2027 (insurance/car.md)",
            unread,
            "Not read: bills/list.md:5: due \"15 February\" is not a date. Write a real day as \
             YYYY-MM-DD.",
            "Not read: bills/map.md:5: due holds neither a value nor a list of values. Write one \
             of them.",
            "Not read: insurance/home.md:5: ends \"2027-02-30\" is not a date. Write a real day \
             as YYYY-MM-DD.",
        ],
    );
}

#[test]
fn due_8_a_document_is_shown_when_nobody_can_read_whether_it_is_open() {
    let root = collection("8-open", &[bill("due: 2026-12-29\nprogress: {is: done}")]);
    assert_prints(
        &root,
        &[],
        2,
        &[
            "Water for October: pay by 29 Dec 2026 (bills/water.md)",
            "Not read: bills/water.md:6: progress holds neither a value nor a list of values. \
             Write one of them.",
        ],
    );
}

#[test]
fn due_2_and_due_8_nothing_is_due_only_if_every_date_was_read() {
    let not_read = |path: &str| {
        format!(
            "Not read: {path}:5: due \"2027-02-30\" is not a date. Write a real day as YYYY-MM-DD."
        )
    };
    let bad = "due: 2027-02-30";
    let root = collection("8-only", &[bill(bad)]);
    assert_prints(
        &root,
        &[],
        2,
        &[
            "No date found in the next 90 days, but a date in bills/water.md could not be read. \
             No other date was found.",
            &not_read("bills/water.md"),
        ],
    );
    let hidden = due(&root, &["--hide-paths"]).stdout;
    assert!(!hidden.contains("water"), "{hidden}");

    let root = collection(
        "8-two",
        &[CAR, bill(bad), ("bills/gas.md", "bill", "Gas", bad)],
    );
    assert_prints(
        &root,
        &["--within", "30d"],
        2,
        &[
            "No date found in the next 30 days, but dates in 2 documents could not be read. \
             1 document has dates that can be read.",
            &not_read("bills/gas.md"),
            &not_read("bills/water.md"),
        ],
    );

    let root = collection("8-broken", &[]);
    write(&root, "bills/broken.md", "---\ntype: bill\n");
    let said = due(&root, &[]);
    let line = "No date found in the next 90 days, but not everything could be read. \
                No other date was found.";
    assert_eq!(said.stdout.lines().nth(1), Some(line));
    assert_eq!(said.code, 2);
}

#[test]
fn due_9_which_day_is_today() {
    let root = collection("9", &[bill("due: 2026-12-29")]);
    let folder = root.to_str().unwrap();
    let on = |day: &str| {
        let out = lore(["due", "--folder", folder, "--as-of", day]);
        assert_eq!(out.code, 0, "{}", out.stderr);
        out.stdout
    };
    assert_eq!(
        on("2026-12-29"),
        "as of 29 Dec 2026\nWater for October: pay by 29 Dec 2026 (bills/water.md)\n"
    );
    assert_eq!(
        on("2026-12-30"),
        "as of 30 Dec 2026\noverdue since 29 Dec 2026: Water for October (bills/water.md)\n"
    );
    // Without the option it is the day in UTC, whatever the zone.
    let utc = || lore_core::Date::today_utc().to_string();
    for zone in ["Pacific/Kiritimati", "Pacific/Pago_Pago"] {
        let (before, out, after) = (
            utc(),
            std::process::Command::new(env!("CARGO_BIN_EXE_lore"))
                .args(["due", "--folder", folder, "--format", "json"])
                .env("TZ", zone)
                .output()
                .unwrap(),
            utc(),
        );
        let json: Value = serde_json::from_slice(&out.stdout).unwrap();
        let day = json["as_of"].as_str().unwrap();
        assert!([before.as_str(), after.as_str()].contains(&day), "{day}");
    }
    let said = refused(&root, &["--as-of", "2027-02-30"]);
    let wanted = "lore: --as-of \"2027-02-30\" is not a date. Write a real day as YYYY-MM-DD.\n";
    assert!(said.starts_with(wanted), "{said}");
}

#[test]
fn due_11_the_settings_say_which_labels_count() {
    let root = collection(
        "11",
        &[
            (
                "loans/a.md",
                "loan",
                "Ladder",
                "ends: 2027-01-31\nreturn_by: 2027-01-10",
            ),
            ("loans/b.md", "loan", "Drill", "return_by: 2026-12-10"),
            // A label that its type may not carry does not count.
            ("notes/a.md", "note", "Note", "due: 2026-12-29"),
            // Of a type that the settings do not name the usual ones do.
            ("other/a.md", "letter", "Letter", "due: 2026-12-30"),
        ],
    );
    assert_prints(
        &root,
        &[],
        0,
        &[
            "overdue since 10 Dec 2026: Drill, return_by (loans/b.md)",
            "Letter: due 30 Dec 2026 (other/a.md)",
            "Ladder: return_by 10 Jan 2027 (loans/a.md)",
        ],
    );
    let out = due(&root, &["--labels"]);
    assert_eq!(
        (out.code, out.stdout.as_str()),
        (
            0,
            "insurance: cancel_by, ends\nbill: due\nplan: ends\n\
             guide: last_reviewed + 365 days\nloan: return_by\nnote: no date\n"
        )
    );
    let counted = &answer(&root, &["--labels"], 0)["counted"];
    assert_eq!(
        counted["guide"],
        json!([{"label": "last_reviewed", "days_after": 365}])
    );
    assert_eq!(counted, &answer(&root, &[], 0)["counted"]);
}

#[test]
fn due_12_what_has_ended_is_one_line() {
    let ended = |path, title, ends| (path, "insurance", title, ends);
    let root = collection(
        "12",
        &[
            CAR,
            ended("a.md", "First", "ends: 2020-01-01\ncancel_by: 2019-10-01"),
            ended("b.md", "Second", "ends: 2026-12-23"),
            // It is over whatever its progress is not.
            ("c.md", "plan", "Plan without progress", "ends: 2024-05-31"),
        ],
    );
    let car = "Car insurance: cancel by 28 Feb 2027 (insurance/car.md)";
    let line = "3 have ended. Show them with --all.";
    assert_prints(&root, &[], 0, &[car, line]);
    assert_prints(
        &root,
        &["--all"],
        0,
        &[
            car,
            "Second: ended 23 Dec 2026 (b.md)",
            "Plan without progress: ended 31 May 2024 (c.md)",
            "First: ended 1 Jan 2020 (a.md)",
        ],
    );
    let root = collection("12-one", &[ended("a.md", "First", "ends: 2020-01-01")]);
    assert_prints(
        &root,
        &[],
        0,
        &[
            "Nothing due in the next 90 days. 1 document has dates.",
            "1 has ended. Show it with --all.",
        ],
    );
}

#[test]
fn due_12_an_open_payment_outlasts_its_contract() {
    let root = collection("12-open", &[]);
    let settings = SETTINGS.replace("[ends, cancel_by]", "[ends, cancel_by, due]");
    write(&root, "lore.yaml", settings);
    let page = |path: &str, labels: &str| {
        let text = format!("---\ntype: insurance\ntitle: Car\ndate: 2026-01-01\n{labels}\n---\n");
        write(&root, path, text);
    };
    page("a.md", "ends: 2026-10-31\ndue: 2026-12-01");
    page("b.md", "ends: 2026-10-31\ndue: 2027-01-15");
    page("c.md", "ends: 2026-10-31");
    let open = [
        "overdue since 1 Dec 2026: Car (a.md)",
        "Car: due 15 Jan 2027 (b.md)",
    ];
    let count = "1 has ended. Show it with --all.";
    assert_prints(&root, &[], 0, &[&open[..], &[count]].concat());
    let ended = "Car: ended 31 Oct 2026 (c.md)";
    assert_prints(&root, &["--all"], 0, &[&open[..], &[ended]].concat());
    assert_eq!(answer(&root, &[], 0)["left_out"]["ended"], json!(1));
}

#[test]
fn files_without_labels_are_counted() {
    let root = collection("unlabelled", &[bill("due: 2026-12-29")]);
    write(&root, "notes/a.md", "Text.\n");
    assert_prints(
        &root,
        &[],
        0,
        &[
            "Water for October: pay by 29 Dec 2026 (bills/water.md)",
            "1 file is not labelled yet and is not in this answer.",
        ],
    );
}

#[test]
fn due_10_papers_that_lie_in_the_inbox_for_too_long_are_named() {
    let root = collection("10", &[]);
    write(&root, "inbox/scan-0390.pdf", "paper");
    write(&root, "inbox/letter.md", "# Letter\n");
    write(&root, "inbox/setup.exe", "program");
    let today = Date::today_utc().days_since_epoch();
    let on = |days: i64, more: &[&str]| {
        let day = Date::from_days_since_epoch(today + days).to_string();
        let args = ["due", "--as-of", &day, "--folder", root.to_str().unwrap()];
        let out = lore([&args, more].concat());
        assert_eq!((out.code, &*out.stderr), (0, ""), "{more:?}");
        out.stdout
    };
    let line = "In the inbox for more than 7 days: inbox/letter.md (12 days), \
                inbox/scan-0390.pdf (12 days).";
    assert_eq!(on(12, &[]).lines().last(), Some(line));
    assert!(!on(7, &[]).contains("In the inbox"));
    let json: Value = serde_json::from_str(&on(12, &["--format", "json"])).unwrap();
    let expected = json!([
        {"path": "inbox/letter.md", "days": 12},
        {"path": "inbox/scan-0390.pdf", "days": 12},
    ]);
    assert_eq!(json["in_inbox"], expected);
    let hidden = on(12, &["--hide-paths"]);
    assert!(hidden.contains("7 days: path#"), "{hidden}");
    assert!(!hidden.contains("inbox/"), "{hidden}");
}

#[test]
fn g4_and_g5_a_wrong_call_ends_with_2_and_the_next_step() {
    let root = collection("calls", &[CAR]);
    for (args, message) in [
        (&["--limit", "3"][..], "unknown option `--limit`"),
        (
            &["insurance"],
            "`insurance` is not an option. Name a folder with --folder.",
        ),
        (&["--within"], "--within needs a value"),
        (&["--format", "xml"], "--format `xml` is not text or json"),
    ] {
        let said = refused(&root, args);
        let wanted = format!("lore: {message}\n\nRun `lore due --help` for the options.\n");
        assert_eq!(said, wanted);
    }
    let out = lore(["due", "--help"]);
    assert_eq!((out.code, out.stderr.as_str()), (0, ""));
    assert!(out.stdout.starts_with("usage: lore due "));
}

#[test]
fn g29_json_holds_what_the_text_says() {
    let root = collection(
        "json",
        &[
            CAR,
            bill("progress: open\ndue: 2026-12-01"),
            ("guides/a.md", "guide", "Guide", "last_reviewed: 2026-01-10"),
            ("old.md", "insurance", "Old", "ends: 2020-01-01"),
            ("bad.md", "bill", "Bad", "due: soon"),
            (
                "replaced.md",
                "bill",
                "Replaced",
                "due: 2026-12-30\nreplaced_by: bills/water.md",
            ),
        ],
    );
    write(&root, "notes/a.md", "Text.\n");
    let json = answer(&root, &[], 2);
    let entry = |path: &str, line, title: &str, doc_type: &str, label: &str, value: &str| {
        json!({
            "path": path, "line": line, "title": title, "type": doc_type, "label": label,
            "value": value, "day": value, "state": "coming",
        })
    };
    let mut water = entry(
        "bills/water.md",
        6,
        "Water for October",
        "bill",
        "due",
        "2026-12-01",
    );
    water["state"] = json!("overdue");
    let mut guide = entry(
        "guides/a.md",
        5,
        "Guide",
        "guide",
        "last_reviewed",
        "2026-01-10",
    );
    guide["day"] = json!("2027-01-10");
    let car = entry(
        "insurance/car.md",
        6,
        "Car insurance",
        "insurance",
        "cancel_by",
        "2027-02-28",
    );
    let mut wanted = json!({
        "schema": "lore-due/v1",
        "as_of": TODAY,
        "within": "90d",
        "until": "2027-03-24",
        "paths": "revealed",
        "with_dates": 4,
        "matched": 3,
        "shown": 3,
        "left_out": {
            "replaced": [{"path": "replaced.md", "replaced_by": "bills/water.md"}],
            "ended": 1,
            "not_labelled": 1,
        },
        "not_read": [{
            "path": "bad.md",
            "line": 5,
            "cause": "not-a-date",
            "reason": "due \"soon\" is not a date. Write a real day as YYYY-MM-DD.",
        }],
        "in_inbox": [],
        "links_outside": [],
        "results": [water, guide, car],
    });
    wanted["counted"] = json["counted"].clone();
    assert_eq!(json, wanted);

    let all = answer(&root, &["--all"], 2);
    assert_eq!(all["matched"], json!(4));
    assert_eq!(all["left_out"]["ended"], json!(0));
    assert_eq!(all["results"][3]["state"], json!("ended"));
}

#[test]
fn paths_are_hidden_when_asked() {
    let path = "/Users/example/My Papers/bill.md";
    let titled = format!("\"Bill in {path}\"");
    let bad = format!("due: [\"{path}\", \"/ Shared Papers/bill.md\"]");
    let root = collection(
        "hide",
        &[
            ("cellar/a.md", "bill", &titled, "due: 2026-12-29"),
            ("cellar/b.md", "bill", "B", &bad),
            (
                "cellar/c.md",
                "bill",
                "C",
                "due: 2026-12-29\nreplaced_by: cellar/a.md",
            ),
        ],
    );
    write(&root, "cellar/broken.md", "---\ntype: bill\n");
    let calls = [
        &[][..],
        &["--all"],
        &["--within", path],
        &["--as-of", path],
        &["--format", path],
        &[path],
        &["--folder", path],
        &["--/Users/example/My Papers"],
    ];
    for call in calls {
        for format in ["text", "json"] {
            let args = [&["--format", format], call, &["--hide-paths"]].concat();
            let out = due(&root, &args);
            assert_eq!(out.code, 2, "{args:?}");
            let said = format!("{}{}", out.stdout, out.stderr);
            for part in ["Users", "example", "My Papers", "Shared", "cellar"] {
                assert!(!said.contains(part), "{args:?}: {said}");
            }
            assert!(said.contains("path#"), "{args:?}: {said}");
        }
    }
}

#[test]
fn the_labels_that_count_come_with_what_was_not_read() {
    let root = collection("labels-unread", &[CAR]);
    write(&root, "bills/broken.md", "---\ntype: [\n---\n");
    let out = due(&root, &["--labels"]);
    assert_eq!(out.code, 2);
    let last = out.stdout.lines().last().unwrap();
    assert!(last.starts_with("Not read: bills/broken.md:"), "{last}");
    let not_read = &answer(&root, &["--labels"], 2)["not_read"];
    assert_eq!(not_read, &answer(&root, &[], 2)["not_read"]);
    assert_eq!(not_read[0]["path"], "bills/broken.md");
    let hidden = due(&root, &["--labels", "--hide-paths"]).stdout;
    assert!(!hidden.contains("broken"), "{hidden}");

    fs::remove_file(root.join("bills/broken.md")).unwrap();
    assert_eq!(answer(&root, &["--labels"], 0)["not_read"], json!([]));
    write(&root, ".lore-unfinished.json", "{");
    let out = due(&root, &["--labels"]);
    assert_eq!(out.code, 0);
    let start = "lore: .lore-unfinished.json: ";
    assert!(out.stderr.starts_with(start), "{}", out.stderr);
}

/// The journey: what a household has to do in the next 90 days.
#[test]
fn the_examples_for_personal_affairs_on_24_december() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sets/personal-affairs");
    let root = scratch("due-affairs");
    copy_tree(&source.join("examples"), &root);
    fs::copy(source.join("lore.yaml"), root.join("lore.yaml")).unwrap();
    assert_prints(
        &root,
        &["--within", "90d"],
        0,
        &[
            "overdue since 20 Dec 2026: Dentist, visit in December (bills/2026-12-04-dentist.md)",
            "Electricity for November: pay by 29 Dec 2026 (bills/2026-12-08-electricity.md)",
            "Insurance for damage we cause to others: ends 31 Dec 2026 \
             (insurance/damage-to-others.md)",
            "Internet at home: cancel by 31 Jan 2027 (contracts/internet-at-home.md)",
            "Internet at home: ends 28 Feb 2027 (contracts/internet-at-home.md)",
            "Eye test: due 28 Feb 2027 (health/2025-02-11-eye-test.md)",
            "Car insurance: cancel by 28 Feb 2027 (insurance/car.md)",
            "2 have ended. Show them with --all.",
        ],
    );
}
