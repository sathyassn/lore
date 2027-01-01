//! `lore put` as a user calls it, case by case. The stops at each step are
//! tested in `lore-edit`, where a test can come in between.

mod common;

use std::fs;
use std::path::Path;
use std::process::Command;

use common::{outside, snapshot, without_folder_times, write, Outside};

const RECORD: &str = ".lore-unfinished.json";
const NEXT: &str = "preview, nothing written yet. Run again with --write.\n";
const CAR: [&str; 6] = [
    "put",
    "inbox/scan-0412.pdf",
    "--type",
    "insurance",
    "--name",
    "car",
];
const LABELS: [&str; 2] = ["date=2027-04-01", "ends=2028-03-31"];

struct Run {
    code: i32,
    stdout: String,
    stderr: String,
}

fn lore_in(folder: &Path, args: &[&str]) -> Run {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_lore"));
    cmd.args(args).current_dir(folder);
    let out = common::run_lore(&mut cmd);
    Run {
        code: out.status.code().expect("an exit code"),
        stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
    }
}

/// The folder `affairs` with the ready set and one scan in its inbox.
fn collection(name: &str) -> Outside {
    let top = outside(name);
    let set = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sets/personal-affairs/lore.yaml");
    write(&top, "affairs/lore.yaml", fs::read(set).unwrap());
    write(&top, "affairs/inbox/scan-0412.pdf", b"%PDF \xff scan");
    top
}

fn text(top: &Path, name: &str) -> String {
    fs::read_to_string(top.join(name)).unwrap()
}

/// The call is refused with this message, and nothing changes.
fn refused(top: &Path, args: &[&str], message: &str) {
    let before = without_folder_times(snapshot(top));
    let out = lore_in(&top.join("affairs"), args);
    assert_eq!(
        (out.code, &*out.stdout),
        (2, ""),
        "{args:?}: {}",
        out.stderr
    );
    assert_eq!(out.stderr, format!("lore: {message}\n"), "{args:?}");
    let after = without_folder_times(snapshot(top));
    assert!(before == after, "{args:?} wrote something");
}

#[test]
fn put_1_and_g1_a_scan_gets_its_place_and_its_note() {
    let top = collection("put-1");
    let affairs = top.join("affairs");
    let args = [&CAR[..], &LABELS, &["title=Car insurance", "tags+=car"]].concat();
    let before = snapshot(&top);
    let out = lore_in(&affairs, &args);
    assert_eq!((out.code, &*out.stderr), (0, ""));
    let expected = "\
move inbox/scan-0412.pdf -> insurance/car.pdf; write insurance/car.md
insurance/car.md: + type: insurance
insurance/car.md: + title: Car insurance
insurance/car.md: + date: 2027-04-01
insurance/car.md: + ends: 2028-03-31
";
    assert!(out.stdout.starts_with(expected), "{}", out.stdout);
    assert!(out
        .stdout
        .contains("insurance/car.md: + resource: car.pdf\n"));
    assert!(out.stdout.ends_with(NEXT), "{}", out.stdout);
    assert!(before == snapshot(&top), "the preview wrote something");

    let out = lore_in(&affairs, &[&args[..], &["--write"]].concat());
    assert_eq!((out.code, &*out.stderr), (0, ""));
    let line = "moved inbox/scan-0412.pdf -> insurance/car.pdf; wrote insurance/car.md\n";
    assert_eq!(out.stdout, line);
    let paper = fs::read(affairs.join("insurance/car.pdf")).unwrap();
    assert_eq!(paper, b"%PDF \xff scan");
    let note = text(&top, "affairs/insurance/car.md");
    assert!(note.ends_with("---\n\n# Car insurance\n"), "{note}");
    assert!(!affairs.join("inbox/scan-0412.pdf").exists());
    assert!(!affairs.join(RECORD).exists());
    // Other commands find nothing to say about it.
    let out = lore_in(&affairs, &["check", "--as-of", "2027-05-01"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
}

#[test]
fn put_2_no_type_and_g4_the_next_step() {
    let top = collection("put-2");
    refused(
        &top,
        &["put", "inbox/scan-0412.pdf", "--name", "car"],
        "Give --type. Types: bill, contract, health, identity, insurance, statement, tax.",
    );
    refused(
        &top,
        &[
            "put",
            "inbox/scan-0412.pdf",
            "--name",
            "car",
            "--type",
            "insurence",
        ],
        "Type \"insurence\" is not in lore.yaml. Did you mean \"insurance\"? Nothing moved.",
    );
}

#[test]
fn put_3_a_label_that_is_missing_is_named_and_stops_the_check() {
    let top = collection("put-3");
    let affairs = top.join("affairs");
    let line = "insurance/car.md: ends is missing. An insurance needs: type, title, date, ends.\n";
    let args = [&CAR[..], &LABELS[..1]].concat();
    let out = lore_in(&affairs, &args);
    assert!(out.stdout.contains(line), "{}", out.stdout);
    let out = lore_in(&affairs, &[&args[..], &["--write"]].concat());
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(out.stdout.ends_with(line), "{}", out.stdout);
    assert!(!text(&top, "affairs/insurance/car.md").contains("ends"));
    let out = lore_in(&affairs, &["check", "--as-of", "2027-05-01"]);
    assert_eq!(out.code, 1, "{}", out.stdout);
}

#[test]
fn put_4_g3_g15_and_g34_a_name_that_is_taken() {
    let next = "exists. Give another name with --name. Nothing written.";
    for name in ["insurance/car.md", "insurance/car.pdf"] {
        let top = collection("put-4");
        write(&top, &format!("affairs/{name}"), "mine");
        let args = [&CAR[..], &LABELS, &["--write"]].concat();
        refused(&top, &args, &format!("{name} {next}"));
    }
    for (there, name) in [("Car.md", "car"), ("Gebu\u{308}hr.pdf", "gebühr")] {
        let top = collection("put-4-spelling");
        write(&top, &format!("affairs/insurance/{there}"), "mine");
        let before = snapshot(&top);
        let args = [
            "put",
            "inbox/scan-0412.pdf",
            "--type",
            "insurance",
            "--name",
        ];
        let args = [&args[..], &[name], &LABELS, &["--write"]].concat();
        let out = lore_in(&top.join("affairs"), &args);
        assert_eq!(out.code, 2, "{there}");
        let line = format!("insurance/{there} exists ");
        assert!(out.stderr.contains(&line), "{}", out.stderr);
        assert!(before == snapshot(&top), "{there}");
    }
}

#[test]
fn put_5_several_files_are_one_paper() {
    let top = collection("put-5");
    let affairs = top.join("affairs");
    write(&affairs, "inbox/scan-0413.PDF", "annex");
    let args = [
        "put",
        "inbox/scan-0412.pdf",
        "inbox/scan-0413.PDF",
        "--type=contract",
        "--name=rent-for-the-flat",
        "date=2027-04-01",
        "provider=A landlord",
    ];
    let out = lore_in(&affairs, &args);
    let expected = "\
move inbox/scan-0412.pdf -> contracts/rent-for-the-flat.pdf
move inbox/scan-0413.PDF -> contracts/rent-for-the-flat-annex-1.pdf
write contracts/rent-for-the-flat.md with resource: [rent-for-the-flat.pdf, \
rent-for-the-flat-annex-1.pdf]
";
    assert!(out.stdout.starts_with(expected), "{}", out.stdout);
    let out = lore_in(&affairs, &[&args[..], &["--write"]].concat());
    assert_eq!((out.code, &*out.stderr), (0, ""));
    let annex = text(&top, "affairs/contracts/rent-for-the-flat-annex-1.pdf");
    assert_eq!(annex, "annex");
    assert_eq!(fs::read_dir(affairs.join("inbox")).unwrap().count(), 0);
    let out = lore_in(&affairs, &["check", "--as-of", "2027-05-01"]);
    assert_eq!(out.code, 0, "{}", out.stdout);
}

#[test]
fn put_6_a_paper_that_lies_in_the_collection_already() {
    let top = collection("put-6");
    write(&top, "affairs/insurance/home.pdf", b"%PDF \xff scan");
    let args = [&CAR[..], &LABELS].concat();
    let cause = "inbox/scan-0412.pdf is the same file as insurance/home.pdf. Nothing written.";
    refused(&top, &args, cause);

    let top = collection("put-6-twice");
    write(&top, "affairs/inbox/again.pdf", b"%PDF \xff scan");
    let both = [
        "put",
        "inbox/scan-0412.pdf",
        "inbox/again.pdf",
        "--name=car",
    ];
    let cause = "inbox/again.pdf is the same file as inbox/scan-0412.pdf. Nothing written.";
    refused(&top, &[&both[..], &["--type=insurance"]].concat(), cause);
}

#[test]
fn put_6_a_paper_with_a_note_and_one_with_a_link() {
    let top = collection("put-6-note");
    let affairs = top.join("affairs");
    let args = [&CAR[..], &LABELS].concat();
    write(&affairs, "inbox/a.md", "[scan](scan-0412.pdf)\n");
    let out = lore_in(&affairs, &args);
    let line = "inbox/a.md:1: a link leads to inbox/scan-0412.pdf. It is not changed.\n";
    assert!(out.stdout.contains(line), "{}", out.stdout);
    write(
        &affairs,
        "inbox/a.md",
        "---\nresource: scan-0412.pdf\n---\n",
    );
    let cause = "inbox/scan-0412.pdf has a note already: inbox/a.md. Nothing written. Move that \
                 note with lore move, and the paper goes along.";
    refused(&top, &args, cause);
}

#[test]
fn put_7_a_markdown_document_keeps_its_labels() {
    let top = collection("put-7");
    let affairs = top.join("affairs");
    let name = "2026-10-06-eye-test.md";
    let document =
        "---\ntype: health\ntitle: Eye test\nperson: me\n---\n[car](../insurance/a.md)\n";
    write(&affairs, &format!("inbox/{name}"), document);
    write(&affairs, "insurance/a.md", "A\n");
    write(
        &affairs,
        "insurance/b.md",
        format!("[test](../inbox/{name})\n"),
    );
    let args = ["put", &format!("inbox/{name}")];
    let out = lore_in(&affairs, &args);
    assert_eq!((out.code, &*out.stderr), (0, ""));
    let missing =
        format!("health/{name}: date is missing. A health needs: type, title, date, person.\n");
    assert!(out.stdout.contains(&missing), "{}", out.stdout);
    let line = format!("move inbox/{name} -> health/{name}");
    assert!(out.stdout.contains(&line), "{}", out.stdout);
    let out = lore_in(&affairs, &[&args[..], &["--write"]].concat());
    assert_eq!((out.code, &*out.stderr), (0, ""));
    assert_eq!(text(&affairs, &format!("health/{name}")), document);
    let link = text(&affairs, "insurance/b.md");
    assert_eq!(link, format!("[test](../health/{name})\n"));
    assert!(!affairs.join("inbox").join(name).exists());

    // From elsewhere it is copied like a paper, and gets no note.
    write(&top, "Downloads/visit.md", document);
    let args = ["put", "../Downloads/visit.md", "--name", "2026-11-02-visit"];
    let out = lore_in(&affairs, &[&args[..], &["--write"]].concat());
    // The date in front is only the one in the labels, and there is none.
    assert_eq!(out.code, 2);
    assert!(out.stderr.contains("A health needs the label date."));
    let dated = document.replace("person", "date: 2026-11-02\nperson");
    write(&top, "Downloads/visit.md", &dated);
    let out = lore_in(&affairs, &[&args[..], &["--write"]].concat());
    assert_eq!((out.code, &*out.stderr), (0, ""));
    assert_eq!(text(&affairs, "health/2026-11-02-visit.md"), dated);
    assert!(!top.join("Downloads/visit.md").exists());
}

#[test]
fn put_7_g10_g11_and_g12_a_document_whose_type_nobody_can_read() {
    let top = collection("put-7-type");
    let args = ["put", "inbox/a.md", "--write"];
    for (document, cause) in [
        (
            "A\n",
            "inbox/a.md: has no labels yet. Add them by hand at the very top: a line ---, the \
             labels, and another line ---.",
        ),
        ("---\ntitle: A\n---\n", "inbox/a.md has no type."),
        ("---\ntype: health\ntype: tax\n---\n", "inbox/a.md:"),
        ("---\ntype health\nx: 1\n---\n", "inbox/a.md"),
    ] {
        write(&top, "affairs/inbox/a.md", document);
        let before = snapshot(&top);
        let out = lore_in(&top.join("affairs"), &args);
        assert_eq!((out.code, &*out.stdout), (2, ""), "{document}");
        assert!(out.stderr.contains(cause), "{}", out.stderr);
        assert!(out.stderr.contains("Nothing moved."), "{}", out.stderr);
        assert!(before == snapshot(&top), "{document}");
    }
    write(&top, "affairs/inbox/a.md", b"\xff");
    let cause = "inbox/a.md is not UTF-8. Nothing moved. Save it as UTF-8.";
    refused(&top, &args, cause);
}

#[test]
fn put_8_and_g17_a_paper_from_outside_leaves_its_old_place() {
    let top = collection("put-8");
    let affairs = top.join("affairs");
    write(&top, "Downloads/scan-0633.pdf", "from outside");
    let args = ["put", "../Downloads/scan-0633.pdf", "--type=insurance"];
    let args = [&args[..], &["--name=car-from-2028"], &LABELS].concat();
    let out = lore_in(&affairs, &args);
    let line = "Downloads/scan-0633.pdf -> insurance/car-from-2028.pdf (leaves Downloads); write \
                insurance/car-from-2028.md\n";
    assert!(out.stdout.contains(line), "{}", out.stdout);
    let out = lore_in(&affairs, &[&args[..], &["--write"]].concat());
    assert_eq!((out.code, &*out.stderr), (0, ""));
    assert!(!top.join("Downloads/scan-0633.pdf").exists());
    let paper = text(&affairs, "insurance/car-from-2028.pdf");
    assert_eq!(paper, "from outside");
    // The place is always inside, whatever the name says.
    write(&top, "Downloads/b.pdf", "b");
    let args = [
        "put",
        "../Downloads/b.pdf",
        "--type=insurance",
        "--name=../b",
    ];
    let cause = "--name takes the name of a file, without a folder. Nothing moved.";
    refused(&top, &args, cause);
}

#[test]
fn put_9_and_g9_a_paper_that_changed_after_the_preview() {
    let top = collection("put-9");
    let affairs = top.join("affairs");
    let args = [&CAR[..], &LABELS].concat();
    let save = [&args[..], &["--save-preview", "../p.json"]].concat();
    assert_eq!(lore_in(&affairs, &save).code, 0);
    write(&affairs, "inbox/scan-0412.pdf", "a new scan");
    let given = [&args[..], &["--preview", "../p.json", "--write"]].concat();
    let cause = "Preview is stale: inbox/scan-0412.pdf changed. Nothing written. Save a new one \
                 with --save-preview.";
    refused(&top, &given, cause);
    // Another label is another change.
    write(&affairs, "inbox/scan-0412.pdf", b"%PDF \xff scan");
    let other = [&given[..], &["provider=A"]].concat();
    let out = lore_in(&affairs, &other);
    assert_eq!(out.code, 2);
    assert!(out
        .stderr
        .contains("Preview is stale: this call changes insurance/car.md"));
    let out = lore_in(&affairs, &given);
    assert_eq!((out.code, &*out.stderr), (0, ""));

    // Without a preview the file counts as it is now, and must be there.
    let write_it = [&args[..], &["--write"]].concat();
    let cause = "inbox/scan-0412.pdf: no such file or folder. Nothing written.";
    refused(&top, &write_it, cause);
}

/// A saved preview may lie anywhere, so it names no private value. The file is
/// compared all the same.
#[test]
fn g9_and_g35_a_private_name_of_a_paper_stands_in_no_preview() {
    let top = collection("put-private-name");
    let affairs = top.join("affairs");
    let paper = "inbox/192.168.0.1.pdf";
    write(&affairs, paper, "a scan");
    let args = ["put", paper, "--type=insurance", "--name=router"];
    let save = [&args[..], &LABELS, &["--save-preview", "../p.json"]].concat();
    let out = lore_in(&affairs, &save);
    assert_eq!((out.code, &*out.stderr), (0, ""));
    let saved = text(&top, "p.json");
    assert!(!saved.contains("192.168"), "{saved}");

    write(&affairs, paper, "a new scan");
    let given = [&args[..], &LABELS, &["--preview", "../p.json", "--write"]].concat();
    let out = lore_in(&affairs, &given);
    assert_eq!((out.code, &*out.stdout), (2, ""));
    let cause = "Preview is stale: path#";
    assert!(out.stderr.contains(cause), "{}", out.stderr);
    assert!(!out.stderr.contains("192.168"), "{}", out.stderr);

    write(&affairs, paper, "a scan");
    let out = lore_in(&affairs, &given);
    assert_eq!((out.code, &*out.stderr), (0, ""));
}

#[test]
fn put_11_15_and_g16_a_wrong_label_moves_nothing() {
    let top = collection("put-11");
    for (label, cause) in [
        (
            "ends=2027-02-30",
            "ends \"2027-02-30\" is not a date. Write a real day as YYYY-MM-DD. Nothing moved.",
        ),
        (
            "date=2027-02-30",
            "date \"2027-02-30\" is not a date. Write a real day as YYYY-MM-DD. Nothing moved.",
        ),
        ("type=bill", "Give the type with --type. Nothing moved."),
        (
            "replaced_by=a.md",
            "Only lore replace names a successor. Nothing moved.",
        ),
        (
            "resource=a.pdf",
            "Lore writes the label resource itself. Nothing moved.",
        ),
    ] {
        refused(&top, &[&CAR[..], &[label, "--write"]].concat(), cause);
    }
    let out = lore_in(&top.join("affairs"), &[&CAR[..], &["color=red"]].concat());
    assert_eq!(out.code, 2);
    let cause = "An insurance has no label \"color\". Labels: ";
    assert!(out.stderr.contains(cause), "{}", out.stderr);
}

#[test]
fn put_12_a_kind_of_file_that_gets_no_note() {
    let top = collection("put-12");
    write(&top, "affairs/inbox/setup.exe", "x");
    refused(
        &top,
        &["put", "inbox/setup.exe", "--type=bill", "--name=setup"],
        "inbox/setup.exe: this kind of file gets no note. Kinds: pdf, jpg, jpeg, png, heic, tif, \
         doc, docx, xls, xlsx, csv, odt, pptx. Add its ending to note_for in lore.yaml, or move \
         it by hand.",
    );
}

#[test]
fn put_13_no_name() {
    let top = collection("put-13");
    refused(
        &top,
        &["put", "inbox/scan-0412.pdf", "--type", "insurance"],
        "Give the paper a name with --name.",
    );
    let out = lore_in(&top.join("affairs"), &CAR);
    assert!(out.stdout.contains("insurance/car.md: + title: Car\n"));
}

/// Leaves the collection as a kill after the copy does.
fn stopped_after_the_copy(name: &str) -> (Outside, Vec<&'static str>) {
    let top = collection(name);
    let affairs = top.join("affairs");
    let args = [&CAR[..], &LABELS].concat();
    let names: Vec<String> = args[1..].iter().map(|name| name.to_string()).collect();
    let call = lore_core::unfinished::call_of_filing("put", &names, None);
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let writes = [
        ("insurance/car.pdf", false),
        ("insurance/car.md", false),
        ("inbox/scan-0412.pdf", false),
    ];
    write(&affairs, "insurance/car.pdf", b"%PDF \xff scan");
    let mut record = common::record(&affairs, ("put", &refs), &call, &writes);
    for write in record["writes"].as_array_mut().unwrap() {
        // Of `%PDF \xff scan`; the note is not there yet.
        write["sha256"] = serde_json::json!(checksum_of_the_scan());
    }
    if let Some((device, file)) = lore_edit::outputs::file_id(&affairs.join("insurance/car.pdf")) {
        record["writes"][0]["device"] = serde_json::json!(device);
        record["writes"][0]["file"] = serde_json::json!(file);
    }
    write(&affairs, RECORD, record.to_string());
    (top, args)
}

fn checksum_of_the_scan() -> String {
    let mut preview = lore_edit::preview::Preview::new("put", Path::new("."));
    preview.reads("scan", b"%PDF \xff scan");
    static SUM_COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = SUM_COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let file = std::env::temp_dir().join(format!("lore-sum-{}-{n}", std::process::id()));
    preview.save(&file).unwrap();
    let saved: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
    fs::remove_file(file).unwrap();
    saved["read"]["scan"].as_str().unwrap().to_string()
}

#[test]
fn put_14_and_g20_the_same_call_says_that_it_finishes_an_earlier_one() {
    let (top, args) = stopped_after_the_copy("put-14");
    let affairs = top.join("affairs");
    let out = lore_in(&affairs, &args);
    let line = "An earlier put stopped after copying insurance/car.pdf. Run the same command \
                again to finish.\n";
    assert!(out.stdout.starts_with(line), "{}{}", out.stdout, out.stderr);
    let out = lore_in(&affairs, &[&args[..], &["--write"]].concat());
    assert_eq!((out.code, &*out.stderr), (0, ""));
    assert!(!affairs.join("inbox/scan-0412.pdf").exists());
    assert!(affairs.join("insurance/car.md").exists());
    assert!(!affairs.join(RECORD).exists());
}

#[test]
fn g21_and_g22_an_unfinished_put_stops_other_commands_and_is_named() {
    let (top, args) = stopped_after_the_copy("put-g22");
    let affairs = top.join("affairs");
    // Each argument as a shell reads it.
    let words = args.iter().map(|word| lore_edit::init::in_quotes(word));
    let call = format!("lore {} --write", words.collect::<Vec<_>>().join(" "));
    // Lore leaves the options as they are.
    let call = call
        .replace("'--type'", "--type")
        .replace("'--name'", "--name");
    let first = format!("Finish the put first: {call}");
    write(&affairs, "bills/a.md", "---\ntype: bill\n---\n");
    for other in [
        &["new", "bill", "B", "--date=2027-01-01", "--write"][..],
        &["set", "bills/a.md", "title=B", "--write"],
        &[
            "put",
            "inbox/scan-0412.pdf",
            "--type=bill",
            "--name=b",
            "--write",
        ],
    ] {
        refused(&top, other, &first);
    }
    let out = lore_in(&affairs, &["check"]);
    assert_eq!(out.code, 1);
    let line = format!("stops   {RECORD}: unfinished put of inbox/scan-0412.pdf. Run: {call}\n");
    assert!(out.stdout.contains(&line), "{}", out.stdout);
    let out = lore_in(&affairs, &["find", "car"]);
    assert_eq!(out.code, 0);
    assert!(out.stderr.contains("unfinished put of"), "{}", out.stderr);
    let out = lore_in(&affairs, &["index"]);
    assert_eq!(out.code, 2, "{}", out.stderr);
}

/// As root nothing is read-only.
#[cfg(unix)]
fn may_write_everywhere(folder: &Path) -> bool {
    fs::File::create(folder.join("try")).is_ok()
}

#[cfg(unix)]
#[test]
fn g7_and_g27_a_source_or_a_folder_without_the_right_to_write() {
    use std::os::unix::fs::PermissionsExt;
    let set = |path: &Path, mode| {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    };
    let args = [&CAR[..], &LABELS, &["--write"]].concat();
    for (name, closed, open, cause) in [
        (
            "inbox/scan-0412.pdf",
            0o444,
            0o644,
            "inbox/scan-0412.pdf is read-only. Nothing written. Make it writable or leave it out.",
        ),
        (
            "inbox",
            0o555,
            0o755,
            "inbox/ cannot be written. Nothing written.",
        ),
        (
            "insurance",
            0o555,
            0o755,
            "insurance/ cannot be written. Nothing written.",
        ),
    ] {
        let top = collection("put-read-only");
        let affairs = top.join("affairs");
        fs::create_dir(affairs.join("insurance")).unwrap();
        let path = affairs.join(name);
        set(&path, closed);
        if path.is_dir() && may_write_everywhere(&path) {
            set(&path, open);
            continue;
        }
        refused(&top, &args, cause);
        set(&path, open);
    }
}

#[cfg(unix)]
#[test]
fn g14_a_link_is_neither_a_source_nor_a_place() {
    use std::os::unix::fs::symlink;
    let top = collection("put-link");
    let affairs = top.join("affairs");
    symlink("scan-0412.pdf", affairs.join("inbox/link.pdf")).unwrap();
    let args = ["put", "inbox/link.pdf", "--type=insurance", "--name=car"];
    let cause = "inbox/link.pdf is a link. Nothing written. Name the file that it leads to.";
    refused(&top, &args, cause);
    fs::create_dir(top.join("other")).unwrap();
    symlink("../other", affairs.join("insurance")).unwrap();
    let args = [&CAR[..], &LABELS, &["--write"]].concat();
    let cause = "insurance/ leads out of the collection. Nothing written.";
    refused(&top, &args, cause);
}

#[test]
fn g5_and_g18_a_name_that_begins_with_a_dash_and_a_wrong_call() {
    let top = collection("put-dash");
    let affairs = top.join("affairs");
    write(&affairs, "-a=b.pdf", "dash");
    let args = ["put", "--type=insurance", "--name=car", "--write"];
    let args = [&args[..], &LABELS, &["--", "-a=b.pdf"]].concat();
    let out = lore_in(&affairs, &args);
    assert_eq!((out.code, &*out.stderr), (0, ""));
    assert_eq!(text(&affairs, "insurance/car.pdf"), "dash");
    for wrong in [
        &["put"][..],
        &["put", "a.pdf", "--wrte"],
        &["put", "a.pdf", "ends="],
    ] {
        let out = lore_in(&affairs, wrong);
        assert_eq!((out.code, &*out.stdout), (2, ""), "{wrong:?}");
        assert!(out.stderr.contains("usage: lore put FILE..."), "{wrong:?}");
    }
}

#[test]
fn g19_a_type_and_a_record_of_codeflow() {
    let top = outside("put-codeflow");
    let set = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../sets/codeflow/lore.yaml");
    write(&top, "affairs/lore.yaml", fs::read(set).unwrap());
    write(&top, "affairs/.codeflow/project.toml", "");
    write(&top, "affairs/inbox/a.pdf", "a");
    let args = ["put", "inbox/a.pdf", "--type=task", "--name=a", "--write"];
    let cause = "Tasks are made by codeflow task new. Nothing moved.";
    refused(&top, &args, cause);
}

#[test]
fn g35_a_key_in_a_label_is_not_repeated() {
    let top = collection("put-key");
    // Put together here, so that no file of this repository holds a key.
    let key = ["ghp_", &"a1B2".repeat(9)].concat();
    let label = format!("provider={key}");
    let args = [&CAR[..], &[&label, "--write"]].concat();
    let cause = "provider holds a key or token. Nothing moved. Leave it out.";
    refused(&top, &args, cause);
}

#[test]
fn g13_a_note_that_lore_could_not_read_again_is_not_written() {
    let top = collection("put-large");
    let settings = text(&top, "affairs/lore.yaml");
    write(
        &top,
        "affairs/lore.yaml",
        format!("max_file_bytes: 60\n{settings}"),
    );
    let args = [&CAR[..], &LABELS, &["--write"]].concat();
    let cause = "would be larger than 60 bytes. Raise max_file_bytes in lore.yaml. Nothing moved.";
    refused(&top, &args, cause);
}

#[test]
fn a_collection_elsewhere_is_named_with_folder() {
    let top = collection("put-folder");
    let args = ["put", "affairs/inbox/scan-0412.pdf", "--folder", "affairs"];
    let args = [&args[..], &["--type=insurance", "--name=car"], &LABELS].concat();
    let out = lore_in(&top, &[&args[..], &["--write"]].concat());
    assert_eq!((out.code, &*out.stderr), (0, ""));
    assert!(top.join("affairs/insurance/car.pdf").exists());
}

#[test]
fn put_document_recovery_checks_name_and_type() {
    let doc = "---\ntype: insurance\ntitle: Car\nends: 2028-03-31\n---\n\n# Car\n";
    let sum = {
        let mut preview = lore_edit::preview::Preview::new("move", Path::new("."));
        preview.reads("doc", doc.as_bytes());
        static DOC_SUM_COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let n = DOC_SUM_COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let file =
            std::env::temp_dir().join(format!("lore-put-doc-sum-{}-{n}", std::process::id()));
        preview.save(&file).unwrap();
        let saved: serde_json::Value =
            serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        fs::remove_file(file).unwrap();
        saved["read"]["doc"].as_str().unwrap().to_string()
    };
    for old_removed in [false, true] {
        let top = collection(&format!("put-doc-recover-{old_removed}"));
        let affairs = top.join("affairs");
        if !old_removed {
            write(&affairs, "inbox/car.md", doc);
        }
        write(&affairs, "insurance/car.md", doc);
        let mark = lore_core::unfinished::mark_of(&affairs.canonicalize().unwrap());
        let call = "lore move inbox/car.md insurance/car.md --write";
        let record = serde_json::json!({
            "schema": "lore-unfinished/v1",
            "collection": mark,
            "command": "move",
            "names": ["inbox/car.md", "insurance/car.md"],
            "call": call,
            "writes": [
                {"path": "insurance/car.md", "written": true, "sha256": sum},
                {"path": "inbox/car.md", "written": old_removed, "sha256": sum},
            ]
        });
        write(&affairs, RECORD, record.to_string());

        // Retrying with a different --name must not finish the original move.
        let out = lore_in(
            &affairs,
            &["put", "inbox/car.md", "--name=other", "--write"],
        );
        assert_eq!(out.code, 2, "{}{}", out.stdout, out.stderr);
        assert!(
            out.stderr
                .contains(&format!("Finish the move first: {call}")),
            "{}",
            out.stderr
        );
        assert!(affairs.join(RECORD).exists());
        assert!(!affairs.join("insurance/other.md").exists());

        // Retrying with a mismatched --type must also be refused.
        let out = lore_in(&affairs, &["put", "inbox/car.md", "--type=bill", "--write"]);
        assert_eq!(out.code, 2, "{}{}", out.stdout, out.stderr);
        assert!(
            out.stderr
                .contains("has the type insurance, and the call says bill"),
            "{}",
            out.stderr
        );
        assert!(affairs.join(RECORD).exists());

        // Retrying with matching arguments completes the interrupted move.
        let out = lore_in(&affairs, &["put", "inbox/car.md", "--write"]);
        assert_eq!((out.code, &*out.stderr), (0, ""));
        assert!(!affairs.join("inbox/car.md").exists());
        assert_eq!(text(&affairs, "insurance/car.md"), doc);
        assert!(!affairs.join(RECORD).exists());
    }
}

#[cfg(unix)]
#[test]
fn put_second_try_keeps_existing_destination_rights_including_0444() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |m| fs::Permissions::from_mode(m);
    for (tag, src_mode, dst_mode) in [
        ("put-keep-0444", 0o600, 0o444),
        ("put-private-dst", 0o644, 0o600),
    ] {
        let (top, args) = stopped_after_the_copy(tag);
        let affairs = top.join("affairs");
        let src = affairs.join("inbox/scan-0412.pdf");
        let dst = affairs.join("insurance/car.pdf");
        fs::set_permissions(&src, mode(src_mode)).unwrap();
        fs::set_permissions(&dst, mode(dst_mode)).unwrap();
        let out = lore_in(&affairs, &[&args[..], &["--write"]].concat());
        assert_eq!((out.code, &*out.stderr), (0, ""), "{tag}");
        assert!(!src.exists(), "{tag}");
        assert_eq!(
            fs::metadata(&dst).unwrap().permissions().mode() & 0o777,
            dst_mode,
            "{tag}"
        );
        fs::set_permissions(&dst, mode(0o644)).unwrap();
    }
}

#[cfg(unix)]
#[test]
fn put_group_stays_on_retry_and_moves_on_fresh_run() {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let mode = |m| fs::Permissions::from_mode(m);
    let (top, args) = stopped_after_the_copy("put-group-retry");
    let affairs = top.join("affairs");
    let src = affairs.join("inbox/scan-0412.pdf");
    let dst = affairs.join("insurance/car.pdf");
    let orig = fs::metadata(&dst).unwrap().gid();
    let groups = rustix::process::getgroups().unwrap_or_default();
    let Some(other) = groups.iter().map(|g| g.as_raw()).find(|g| *g != orig) else {
        eprintln!("skipped: this user belongs to one group only");
        return;
    };
    let group = rustix::fs::Gid::from_raw(other);
    rustix::fs::fchown(fs::File::open(&src).unwrap(), None, Some(group)).unwrap();
    fs::set_permissions(&src, mode(0o644)).unwrap();
    fs::set_permissions(&dst, mode(0o644)).unwrap();
    let out = lore_in(&affairs, &[&args[..], &["--write"]].concat());
    assert_eq!((out.code, &*out.stderr), (0, ""));
    assert!(!src.exists());
    assert_eq!(fs::metadata(&dst).unwrap().gid(), orig);

    // A fresh run transfers the source group and mode at the end.
    let top = collection("put-group-fresh");
    let affairs = top.join("affairs");
    let src = affairs.join("inbox/scan-0412.pdf");
    let dst = affairs.join("insurance/car.pdf");
    rustix::fs::fchown(fs::File::open(&src).unwrap(), None, Some(group)).unwrap();
    fs::set_permissions(&src, mode(0o640)).unwrap();
    let out = lore_in(&affairs, &[&args[..], &["--write"]].concat());
    assert_eq!((out.code, &*out.stderr), (0, ""));
    assert!(!src.exists());
    let meta = fs::metadata(&dst).unwrap();
    assert_eq!(meta.gid(), other);
    assert_eq!(meta.permissions().mode() & 0o777, 0o640);
}

#[cfg(unix)]
#[test]
fn put_second_try_with_unreadable_source_verifies_copy_and_reports_errors() {
    use std::os::unix::fs::PermissionsExt;
    let mode = |m| fs::Permissions::from_mode(m);
    let (top, args) = stopped_after_the_copy("put-unreadable-src");
    let affairs = top.join("affairs");
    let src = affairs.join("inbox/scan-0412.pdf");
    let dst = affairs.join("insurance/car.pdf");
    fs::set_permissions(&src, mode(0o000)).unwrap();
    let unreadable = fs::File::open(&src).is_err();
    if !unreadable {
        fs::set_permissions(&src, mode(0o644)).unwrap();
        eprintln!("skipped: this user may read mode 000 files");
        return;
    }
    fs::set_permissions(&dst, mode(0o644)).unwrap();

    // Preview without --write leaves the disk untouched.
    let out = lore_in(&affairs, &args);
    assert_eq!(out.code, 2, "{}{}", out.stdout, out.stderr);
    assert_eq!(
        fs::metadata(&dst).unwrap().permissions().mode() & 0o777,
        0o644
    );

    // With --write, Lore's own copy (matching device, inode and checksum) is
    // made owner-only.
    let out = lore_in(&affairs, &[&args[..], &["--write"]].concat());
    assert_eq!(out.code, 2, "{}{}", out.stdout, out.stderr);
    assert!(
        out.stderr
            .contains("insurance/car.pdf was made readable for its owner only."),
        "{}",
        out.stderr
    );
    assert_eq!(
        fs::metadata(&dst).unwrap().permissions().mode() & 0o777,
        0o600
    );

    // An editor replacing the file with a new inode (same bytes) is left alone.
    let editor = affairs.join("insurance/editor.pdf");
    fs::write(&editor, b"%PDF \xff scan").unwrap();
    fs::set_permissions(&editor, mode(0o644)).unwrap();
    fs::rename(&editor, &dst).unwrap();
    let out = lore_in(&affairs, &[&args[..], &["--write"]].concat());
    assert_eq!(out.code, 2, "{}{}", out.stdout, out.stderr);
    assert!(
        out.stderr
            .contains("insurance/car.pdf was left alone because it is not the file Lore wrote.")
            && !out.stderr.contains("was made readable"),
        "{}",
        out.stderr
    );
    assert_eq!(
        fs::metadata(&dst).unwrap().permissions().mode() & 0o777,
        0o644
    );
    fs::set_permissions(&src, mode(0o644)).unwrap();

    // An in-place edit (same inode, different bytes) is also left alone.
    let (top, args) = stopped_after_the_copy("put-unreadable-edited");
    let affairs = top.join("affairs");
    let src = affairs.join("inbox/scan-0412.pdf");
    let dst = affairs.join("insurance/car.pdf");
    fs::write(&dst, b"edited in place").unwrap();
    fs::set_permissions(&dst, mode(0o644)).unwrap();
    fs::set_permissions(&src, mode(0o000)).unwrap();
    let out = lore_in(&affairs, &[&args[..], &["--write"]].concat());
    fs::set_permissions(&src, mode(0o644)).unwrap();
    assert_eq!(out.code, 2, "{}{}", out.stdout, out.stderr);
    assert!(
        out.stderr
            .contains("insurance/car.pdf was left alone because it is not the file Lore wrote.")
            && !out.stderr.contains("was made readable"),
        "{}",
        out.stderr
    );
    assert_eq!(
        fs::metadata(&dst).unwrap().permissions().mode() & 0o777,
        0o644
    );

    // When Lore cannot open or change the copy, it reports the error and never
    // claims the copy was made owner-only.
    let (top, args) = stopped_after_the_copy("put-unreadable-copy");
    let affairs = top.join("affairs");
    let src = affairs.join("inbox/scan-0412.pdf");
    let dst = affairs.join("insurance/car.pdf");
    fs::set_permissions(&src, mode(0o000)).unwrap();
    fs::set_permissions(&dst, mode(0o000)).unwrap();
    let out = lore_in(&affairs, &[&args[..], &["--write"]].concat());
    fs::set_permissions(&src, mode(0o644)).unwrap();
    fs::set_permissions(&dst, mode(0o644)).unwrap();
    assert_eq!(out.code, 2, "{}{}", out.stdout, out.stderr);
    assert!(
        out.stderr
            .contains("Could not make insurance/car.pdf readable for its owner only:")
            && !out.stderr.contains("was made readable"),
        "{}",
        out.stderr
    );
}

#[cfg_attr(
    not(target_os = "linux"),
    ignore = "only Linux exposes POSIX access lists through xattrs"
)]
#[test]
fn put_second_try_strips_access_list_on_copy_when_source_is_unreadable() {
    #[cfg(target_os = "linux")]
    {
        use std::os::unix::fs::{MetadataExt, PermissionsExt};
        let mode = |m| fs::Permissions::from_mode(m);
        let (top, args) = stopped_after_the_copy("put-acl-retry");
        let affairs = top.join("affairs");
        let src = affairs.join("inbox/scan-0412.pdf");
        let dst = affairs.join("insurance/car.pdf");
        fs::set_permissions(&src, mode(0o000)).unwrap();
        let unreadable = fs::File::open(&src).is_err();
        if !unreadable {
            fs::set_permissions(&src, mode(0o644)).unwrap();
            eprintln!("skipped: this user may read mode 000 files");
            return;
        }
        fs::set_permissions(&dst, mode(0o644)).unwrap();
        const ALL: u32 = u32::MAX;
        let file = fs::File::open(&dst).unwrap();
        let uid = file.metadata().unwrap().uid();
        let mut list = 2u32.to_le_bytes().to_vec();
        for (tag, rights, id) in [
            (0x01u16, 6u16, ALL),
            (0x02, 4, uid),
            (0x04, 4, ALL),
            (0x10, 4, ALL),
            (0x20, 4, ALL),
        ] {
            list.extend(tag.to_le_bytes());
            list.extend(rights.to_le_bytes());
            list.extend(id.to_le_bytes());
        }
        let flags = rustix::fs::XattrFlags::empty();
        if rustix::fs::fsetxattr(&file, "system.posix_acl_access", &list, flags).is_err() {
            fs::set_permissions(&src, mode(0o644)).unwrap();
            eprintln!("skipped: this disk keeps no access lists");
            return;
        }
        let out = lore_in(&affairs, &[&args[..], &["--write"]].concat());
        fs::set_permissions(&src, mode(0o644)).unwrap();
        assert_eq!(out.code, 2, "{}{}", out.stdout, out.stderr);
        assert!(
            out.stderr
                .contains("insurance/car.pdf was made readable for its owner only."),
            "{}",
            out.stderr
        );
        assert!(src.exists());
        assert_eq!(
            fs::metadata(&dst).unwrap().permissions().mode() & 0o777,
            0o600
        );
        let mut buf = [0u8; 1024];
        let file = fs::File::open(&dst).unwrap();
        assert!(
            rustix::fs::fgetxattr(&file, "system.posix_acl_access", &mut buf[..]).is_err(),
            "POSIX ACL was not removed"
        );
    }
}

#[test]
fn put_1_filed_paper_is_found_by_lore_find() {
    let top = collection("put-find-journey");
    let affairs = top.join("affairs");
    let args = [
        &CAR[..],
        &LABELS,
        &["title=Car insurance", "tags+=car", "--write"],
    ]
    .concat();
    let put = lore_in(&affairs, &args);
    assert_eq!((put.code, &*put.stderr), (0, ""));
    let check = lore_in(&affairs, &["check", "--as-of", "2027-05-01"]);
    assert_eq!(check.code, 0, "{}", check.stdout);
    let found = lore_in(
        &affairs,
        &[
            "find",
            "--type",
            "insurance",
            "Car",
            "--as-of",
            "2027-05-01",
        ],
    );
    assert_eq!(found.code, 0, "{}", found.stderr);
    assert!(
        found.stdout.contains("insurance/car.md"),
        "lore find did not name filed paper:\n{}",
        found.stdout
    );
}

/// Unix only: invokes POSIX `sh` with `:`-separated `PATH`.
#[cfg(unix)]
#[test]
fn g22_stopped_put_with_tilde_name_finishes_from_shown_command() {
    let top = collection("put-tilde-name");
    let affairs = top.join("affairs");
    let args = [
        &[
            "put",
            "inbox/scan-0412.pdf",
            "--type",
            "insurance",
            "--name",
            "~draft",
        ][..],
        &LABELS,
    ]
    .concat();
    let names: Vec<String> = args[1..].iter().map(|name| name.to_string()).collect();
    let call = lore_core::unfinished::call_of_filing("put", &names, None);
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let writes = [
        ("insurance/draft.pdf", false),
        ("insurance/draft.md", false),
        ("inbox/scan-0412.pdf", false),
    ];
    write(&affairs, "insurance/draft.pdf", b"%PDF \xff scan");
    let mut record = common::record(&affairs, ("put", &refs), &call, &writes);
    for write in record["writes"].as_array_mut().unwrap() {
        write["sha256"] = serde_json::json!(checksum_of_the_scan());
    }
    if let Some((device, file)) = lore_edit::outputs::file_id(&affairs.join("insurance/draft.pdf"))
    {
        record["writes"][0]["device"] = serde_json::json!(device);
        record["writes"][0]["file"] = serde_json::json!(file);
    }
    write(&affairs, RECORD, record.to_string());

    let check = lore_in(&affairs, &["check"]);
    assert_eq!(check.code, 1, "{}{}", check.stdout, check.stderr);
    let shown = check
        .stdout
        .split_once("Run: ")
        .expect("Run: line")
        .1
        .lines()
        .next()
        .unwrap()
        .to_string();
    assert!(
        shown.contains("--name '~draft'") && !shown.contains("./~draft"),
        "non-path --name must keep '~draft', got: {shown}"
    );

    let bin_dir = Path::new(env!("CARGO_BIN_EXE_lore")).parent().unwrap();
    let path = format!(
        "{}:{}",
        bin_dir.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let mut cmd = Command::new("sh");
    cmd.args(["-c", &shown])
        .current_dir(&affairs)
        .env("PATH", &path);
    let finished = common::run_lore(&mut cmd);
    assert_eq!(
        finished.status.code(),
        Some(0),
        "running shown put command failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&finished.stdout),
        String::from_utf8_lossy(&finished.stderr)
    );
    assert!(!affairs.join("inbox/scan-0412.pdf").exists());
    assert!(affairs.join("insurance/draft.pdf").exists());
    assert!(affairs.join("insurance/draft.md").exists());
    assert!(!affairs.join(RECORD).exists());
}

#[test]
fn g22_stopped_put_masks_label_with_slash_and_percent_encoded_name() {
    let top = collection("put-label-pct");
    let affairs = top.join("affairs");
    let args = [
        &CAR[..],
        &LABELS,
        &["note=refs/jo@corp.test/%6a%6f%40corp.test"],
    ]
    .concat();
    let names: Vec<String> = args[1..].iter().map(|name| name.to_string()).collect();
    let call = lore_core::unfinished::call_of_filing("put", &names, None);
    let refs: Vec<&str> = names.iter().map(String::as_str).collect();
    let writes = [
        ("insurance/car.pdf", false),
        ("insurance/car.md", false),
        ("inbox/scan-0412.pdf", false),
    ];
    write(&affairs, "insurance/car.pdf", b"%PDF \xff scan");
    let mut record = common::record(&affairs, ("put", &refs), &call, &writes);
    for write in record["writes"].as_array_mut().unwrap() {
        write["sha256"] = serde_json::json!(checksum_of_the_scan());
    }
    write(&affairs, RECORD, record.to_string());

    for extra in [&[][..], &["--format", "json"][..]] {
        let mut check_args = vec!["check"];
        check_args.extend_from_slice(extra);
        let out = lore_in(&affairs, &check_args);
        let combined = format!("{}{}", out.stdout, out.stderr);
        assert!(
            !combined.contains("%6a") && !combined.contains("corp.test"),
            "percent-encoded private label leaked ({extra:?}):\n{combined}"
        );
        assert!(
            combined.contains("'note=refs/[hidden]/[hidden]'")
                && combined.contains("Put the hidden path in by hand."),
            "missing masked label or hint ({extra:?}):\n{combined}"
        );
    }
}

#[test]
fn put_refuses_paper_larger_than_64_mib() {
    let top = collection("put-too-large");
    let affairs = top.join("affairs");
    let over = lore_core::folder::MAX_OUTPUT_BYTES + 1;
    let huge = affairs.join("inbox/huge.pdf");
    let file = fs::File::create(&huge).unwrap();
    file.set_len(over).unwrap();

    for extra in [&[][..], &["--write"][..]] {
        let mut args = vec![
            "put",
            "inbox/huge.pdf",
            "--type",
            "insurance",
            "--name",
            "huge",
        ];
        args.extend_from_slice(extra);
        let out = lore_in(&affairs, &args);
        assert_eq!(out.code, 2, "{extra:?}: {}", out.stderr);
        assert!(
            out.stderr.contains("inbox/huge.pdf")
                && out.stderr.contains("67108865 bytes")
                && out.stderr.contains("64 MiB")
                && out.stderr.contains("Nothing written."),
            "{extra:?}: {}",
            out.stderr
        );
        assert!(!affairs.join("insurance/huge.pdf").exists());
        assert!(!affairs.join("insurance/huge.md").exists());
        assert_eq!(fs::metadata(&huge).unwrap().len(), over);
    }
}
