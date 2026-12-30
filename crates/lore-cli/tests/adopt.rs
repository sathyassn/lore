//! `lore adopt`: one test for each case in `docs/cases/adopt.md`, and the rules
//! for every command that it has to keep. A stop at every single step is tested
//! in `lore-edit`.

mod common;

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use common::{outside, record, snapshot, write, Outside};

const SETTINGS: &str = "\
checks: {orphans: off}
exclude: [\"drafts/**\"]
matters: [buying-a-flat]
labels:
  status: {form: word}
  replaced_by: {form: path}
always_optional: [replaced_by]
types:
  guide: {folder: guides, also_in: [runbooks], file_name: plain, required: [status]}
  insurance: {folder: insurance}
  bill: {folder: bills, file_name: day}
  plan: {folder: plans, file_name: plain}
  note: {folder: notes}
";

const PREVIEW: &str = "preview, nothing written yet. Run again with --write.\n";

/// The next step for labels that Lore cannot know.
const SET_THEM: &str = "Give the missing labels, in the folder of lore.yaml, with: lore set \
                        FILE... LABEL=VALUE... --write";

/// The same step while the run still has files to write.
fn set_them_after() -> String {
    format!(
        "Repeat the same command with --write first. Then g{}",
        &SET_THEM[1..]
    )
}

struct Project(Outside);

struct Run {
    code: i32,
    stdout: String,
    stderr: String,
}

impl Run {
    /// Whether the overview holds this line in one of its lists.
    fn has(&self, line: &str) -> bool {
        self.stdout.lines().any(|l| l.trim_start() == line)
    }

    fn shows(&self, line: &str) {
        assert!(
            self.has(line),
            "no line `{line}` in:\n{}{}",
            self.stdout,
            self.stderr
        );
    }
}

impl Project {
    fn new(name: &str, files: &[(&str, &str)]) -> Project {
        let project = Project(outside(&format!("adopt-{name}")));
        write(&project.0, ".git/config", "[core]\n");
        project.put("lore.yaml", SETTINGS);
        for (file, text) in files {
            project.put(file, text);
        }
        project
    }

    fn root(&self) -> PathBuf {
        self.0.join("docs")
    }

    fn put(&self, name: &str, text: impl AsRef<[u8]>) {
        write(&self.root(), name, text);
    }

    fn text(&self, name: &str) -> String {
        fs::read_to_string(self.root().join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    fn has(&self, name: &str) -> bool {
        self.root().join(name).exists()
    }

    fn lore(&self, args: &[&str]) -> Run {
        let out = Command::new(env!("CARGO_BIN_EXE_lore"))
            .args(args)
            .current_dir(self.root())
            .output()
            .expect("lore runs");
        Run {
            code: out.status.code().expect("an exit code"),
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        }
    }

    /// The call without `--write`, which must not change a byte.
    fn preview(&self, args: &[&str]) -> Run {
        let before = snapshot(&self.0);
        let out = self.lore(&[&["adopt"], args].concat());
        assert!(snapshot(&self.0) == before, "the preview changed something");
        out
    }

    fn write(&self, args: &[&str]) -> Run {
        let out = self.lore(&[&["adopt", "--write"], args].concat());
        for path in snapshot(&self.0).keys() {
            let name = path.display().to_string();
            assert!(!name.contains(".lore-"), "{name} is left");
        }
        out
    }

    /// The call is refused with this text and changes nothing.
    fn refuses(&self, args: &[&str], message: &str) {
        let before = snapshot(&self.0);
        let out = self.lore(&[&["adopt", "--write"], args].concat());
        assert_eq!((out.code, &*out.stdout), (2, ""), "{}", out.stderr);
        assert!(out.stderr.contains(message), "{}", out.stderr);
        assert!(snapshot(&self.0) == before, "a refused call wrote");
    }
}

#[test]
fn adopt_1_and_g1_the_first_run_only_shows_folder_by_folder() {
    let project = Project::new(
        "first",
        &[
            ("guides/battery.md", "# Replace the battery\n"),
            ("guides/deep/line.md", "text\n"),
            ("plan/a.md", "# A\n"),
            ("misc/b.md", "# B\n"),
            ("top.md", "# Top\n"),
        ],
    );
    let out = project.preview(&[]);
    assert_eq!((out.code, &*out.stderr), (0, ""));
    out.shows("guides/ 2 documents -> guide (sure)");
    out.shows("plan/ 1 document -> plan (unsure: only the name of the folder fits)");
    out.shows("misc/ 1 document (unsure: no type has this folder)");
    out.shows("./ 1 document (unsure: no type has this folder)");
    out.shows(
        "guides/battery.md: + type: guide, + title: \"Replace the battery\", date is missing, \
         status is missing (0 of 4 labels were there)",
    );
    out.shows(&set_them_after());
    out.shows("Not yet labelled: 5. After this run: 5.");
    let end = format!(
        "Would add labels to 2 documents, 2 still lack required labels (date, status).\n{PREVIEW}"
    );
    assert!(out.stdout.ends_with(&end), "{}", out.stdout);
}

#[test]
fn adopt_2_a_folder_with_several_types_is_never_labelled_as_a_whole() {
    let labels = "---\ntype: note\ntitle: N\ndate: 2026-03-01\n---\n";
    let project = Project::new(
        "mixed",
        &[
            ("plans/a.md", "# A\n"),
            ("plans/b.md", labels),
            // The name of a bill, which a guide must not have.
            ("guides/2026-03-01-power.md", "# Power\n"),
            ("guides/c.md", "# C\n"),
            ("buying-a-flat/offer.md", "# Offer\n"),
        ],
    );
    let out = project.preview(&[]);
    out.shows(
        "plans/ 2 documents (1 not labelled) -> plan (unsure: mixed, b.md has the type note)",
    );
    out.shows(
        "guides/ 2 documents -> guide (unsure: mixed, 2026-03-01-power.md is named like a bill)",
    );
    out.shows("buying-a-flat/ 1 document (unsure: mixed, a matter holds several types)");
    out.shows("plans/: mixed. 1 document to read one by one:");
    out.shows("plans/a.md");
    // The names in the list count from there, whatever folder the call ran in.
    out.shows(
        "Give them their type, in the folder of lore.yaml, with: lore adopt PATH... --type TYPE \
         --write",
    );
    let before = snapshot(&project.0);
    assert!(project.write(&[]).stdout.ends_with("Nothing to write.\n"));
    assert!(snapshot(&project.0) == before);

    let cause = "plans/ holds several types: b.md has the type note. Nothing written. Name its \
                 documents one by one.";
    project.refuses(&["plans", "--type", "plan"], cause);
    // One by one it is what somebody has read and decided.
    let out = project.write(&["plans/a.md", "--type", "plan"]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    let new = "---\ntype: plan\ntitle: A\n---\n\n# A\n";
    assert_eq!(project.text("plans/a.md"), new);
    assert_eq!(project.text("plans/b.md"), labels);
    assert_eq!(project.text("guides/c.md"), "# C\n");
}

#[test]
fn a_folder_that_is_not_sure_gets_its_type_from_the_call() {
    let project = Project::new(
        "given",
        &[("misc/2026-03-01-a.md", "# A\n"), ("misc/b.pdf", "%PDF")],
    );
    let out = project.preview(&[]);
    out.shows("misc/2026-03-01-a.md");
    out.shows("misc/b.pdf");
    let out = project.write(&["misc", "--type", "note"]);
    out.shows("Added labels to 1 document and wrote 1 note.");
    let new = "---\ntype: note\ntitle: A\ndate: 2026-03-01\n---\n\n# A\n";
    assert_eq!(project.text("misc/2026-03-01-a.md"), new);
    assert!(project.text("misc/b.md").contains("type: note\n"));
    let types = "Type \"nota\" is not in lore.yaml.";
    project.refuses(&["misc", "--type", "nota"], types);
    project.refuses(&["--type", "note"], "--type needs the files or folders");
}

#[test]
fn adopt_3_labels_with_other_names_are_named_and_kept() {
    let old = "---\ncreated: 2026-01-01\nsuperseded_by: b.md\n---\n# A\n";
    let project = Project::new("names", &[("guides/a.md", old), ("guides/b.md", "# B\n")]);
    let out = project.write(&[]);
    out.shows(
        "guides/a.md has superseded_by. This collection uses replaced_by: lore set guides/a.md \
         --rename superseded_by=replaced_by, or keep the name with a line in lore.yaml.",
    );
    let new = old.replace("b.md\n", "b.md\ntype: guide\ntitle: A\n");
    assert_eq!(project.text("guides/a.md"), new);
    let args = [
        "set",
        "guides/a.md",
        "--rename",
        "superseded_by=replaced_by",
    ];
    let out = project.lore(&args);
    assert_eq!(out.code, 0, "the named call is refused: {}", out.stderr);
}

#[test]
fn adopt_4_g4_g10_and_g11_broken_labels_are_listed_and_left() {
    let broken = "---\ntype: guide\ntitle x\n---\n# A\n";
    let double = "---\ntitle: a\ntitle: b\n---\n# B\n";
    let project = Project::new(
        "broken",
        &[("guides/a.md", broken), ("guides/b.md", double)],
    );
    let before = snapshot(&project.0);
    let out = project.write(&[]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    // YAML misses the colon only at the end of the block.
    let line = "  guides/a.md:4: the frontmatter cannot be read (";
    assert!(out.stdout.contains(line), "{}", out.stdout);
    out.shows("Not yet labelled: 2 (before this run 2).");
    out.shows("guides/b.md:3: title stands twice (lines 2 and 3). Remove one. Left as it is.");
    assert!(snapshot(&project.0) == before);
    // The help says the same about the exit status, and which command stops.
    let help = project.lore(&["adopt", "--help"]).stdout;
    let said = "A document whose labels cannot be read or changed is listed and\ngives 0.";
    assert!(help.contains(said), "{help}");
    assert_eq!(project.lore(&["check"]).code, 1);
}

#[test]
fn adopt_5_and_g16_a_date_is_never_guessed() {
    let project = Project::new(
        "date",
        &[
            ("insurance/rent.md", "# Rent, signed 2026-01-02\n"),
            ("insurance/2026-02-30-x.md", "# X\n"),
            ("insurance/2026-03-01-y.md", "# Y\n"),
            ("insurance/2026-03-01car.md", "# Z\n"),
        ],
    );
    let out = project.write(&[]);
    out.shows("Not yet labelled: 3 (before this run 4).");
    assert!(!project.text("insurance/rent.md").contains("\ndate:"));
    assert!(!project
        .text("insurance/2026-03-01car.md")
        .contains("\ndate:"));
    assert!(!project
        .text("insurance/2026-02-30-x.md")
        .contains("\ndate:"));
    assert!(project
        .text("insurance/2026-03-01-y.md")
        .contains("\ndate: 2026-03-01\n"));
    let out = project.preview(&[]);
    out.shows("insurance/rent.md: no date. Counts as not yet labelled.");
}

/// Every label that the type needs is named, for a document and for a note,
/// before and after the run, and no call is shown if none is missing.
#[test]
fn adopt_5_every_missing_label_is_named_with_the_next_step() {
    let project = Project::new(
        "missing",
        &[("guides/a.md", "# A\n"), ("guides/plan.pdf", "%PDF")],
    );
    let note = "write the note guides/plan.md (type guide, title \"Plan\", no date, no status)";
    let out = project.preview(&[]);
    out.shows(&format!("guides/plan.pdf: would {note}"));
    out.shows(&set_them_after());
    project.write(&[]).shows(SET_THEM);
    let out = project.preview(&[]);
    out.shows("guides/a.md: no date and no status. Counts as not yet labelled.");
    out.shows(SET_THEM);
    let labels = ["date=2026-06-01", "status=stable", "--write"];
    let files = ["set", "guides/a.md", "guides/plan.md"];
    let set = project.lore(&[&files[..], &labels].concat());
    assert_eq!(set.code, 0, "{}", set.stderr);
    let out = project.preview(&[]);
    out.shows("Not yet labelled: 0. After this run: 0.");
    assert!(!out.stdout.contains("lore set"), "{}", out.stdout);
}

/// A document that has type, title and date still misses what else its type
/// needs, and so does a note that gets its date from the name.
#[test]
fn adopt_5_a_label_of_the_type_alone_keeps_a_document_on_the_list() {
    let labels = "---\ntype: guide\ntitle: A\ndate: 2026-06-01\n---\n\n# A\n";
    let project = Project::new(
        "one-missing",
        &[
            ("guides/a.md", labels),
            ("guides/2026-06-01-fence.pdf", "%PDF"),
            ("insurance/2026-06-01-car.pdf", "%PDF"),
        ],
    );
    let out = project.preview(&[]);
    out.shows("guides/ 1 document, 1 file without a note -> guide (sure)");
    out.shows("guides/a.md: no status. Counts as not yet labelled.");
    // The note of the car has all that its type needs.
    out.shows("Not yet labelled: 3. After this run: 2.");
    let out = project.write(&[]);
    out.shows("Not yet labelled: 2 (before this run 3).");
    assert_eq!(project.text("guides/a.md"), labels);
    let out = project.preview(&[]);
    out.shows("guides/2026-06-01-fence.md: no status. Counts as not yet labelled.");
    out.shows("Not yet labelled: 2. After this run: 2.");
}

/// `lore set` cannot open a note that nobody has written yet, and a shell
/// parts a path at its spaces.
#[test]
fn adopt_5_the_next_step_can_be_taken_as_it_stands() {
    let project = Project::new(
        "next-step",
        &[("guides/a.md", "# A\n"), ("guides/field notes.pdf", "%PDF")],
    );
    let quotes = "A path with a space needs quotes: 'guides/field notes.md'";
    let out = project.preview(&[]);
    out.shows(&set_them_after());
    out.shows(quotes);
    let out = project.write(&[]);
    out.shows(SET_THEM);
    out.shows(quotes);
    assert!(!out.stdout.contains("first. Then"), "{}", out.stdout);
    // Nothing is left to write, so the call can be made at once.
    let out = project.preview(&[]);
    out.shows(SET_THEM);
    out.shows(quotes);
    let labels = ["date=2026-06-01", "status=stable", "--write"];
    let set = project.lore(&[&["set", "guides/field notes.md"], &labels[..]].concat());
    assert_eq!(set.code, 0, "{}", set.stderr);
    let out = project.preview(&[]);
    out.shows(SET_THEM);
    assert!(!out.stdout.contains("needs quotes"), "{}", out.stdout);
}

/// The path and the type belong to the command, so a bare `lore adopt --write`
/// would not write this note.
#[test]
fn adopt_5_the_next_step_keeps_the_path_and_the_type() {
    let project = Project::new("next-step-type", &[("misc/field notes.pdf", "%PDF")]);
    let call = ["misc/field notes.pdf", "--type", "guide"];
    let out = project.preview(&call);
    out.shows(&set_them_after());
    let note = project.root().join("misc/field notes.md");
    project.write(&[]);
    assert!(!note.exists());
    project.write(&call).shows(SET_THEM);
    assert!(note.exists());
    let labels = ["date=2026-06-01", "status=stable", "--write"];
    let set = project.lore(&[&["set", "misc/field notes.md"], &labels[..]].concat());
    assert_eq!(set.code, 0, "{}", set.stderr);
}

/// `--save-preview` does not go together with `--write`, so the step leads to
/// the last line, which names the call that writes the saved preview.
#[test]
fn adopt_5_the_next_step_after_a_saved_preview_is_the_last_line() {
    let project = Project::new("next-step-saved", &[("misc/plan.pdf", "%PDF")]);
    let file = project.0.join("plan.json");
    let file = file.to_str().expect("a name");
    let call = ["misc/plan.pdf", "--type", "guide"];
    let out = project.lore(&[&["adopt"], &call[..], &["--save-preview", file]].concat());
    let then = format!("Then g{}", &SET_THEM[1..]);
    out.shows(&format!(
        "Write what the preview holds first, as the last line says. {then}"
    ));
    assert!(!out.stdout.contains("Repeat the same"), "{}", out.stdout);
    let last = out.stdout.lines().last().expect("a last line");
    let way = format!("--preview {file} --write in place of --save-preview.");
    assert!(last.ends_with(&way), "{last}");
    project
        .write(&[&call[..], &["--preview", file]].concat())
        .shows(SET_THEM);
    assert!(project.root().join("misc/plan.md").exists());
}

#[test]
fn adopt_7_one_note_for_a_file_without_one() {
    let project = Project::new(
        "note",
        &[
            ("insurance/car.pdf", "%PDF"),
            ("insurance/2026-03-01-house_fire.PDF", "%PDF"),
            ("inbox/scan.pdf", "%PDF"),
        ],
    );
    let out = project.preview(&[]);
    out.shows(
        "insurance/car.pdf: would write the note insurance/car.md (type insurance, title \"Car\", \
         no date)",
    );
    out.shows("insurance/ 0 documents, 2 files without a note -> insurance (sure)");
    out.shows("In the inbox: 1 paper. File them in the folder of their type.");
    let out = project.write(&[]);
    out.shows("Added labels to 0 documents and wrote 2 notes.");
    let note = "---\ntype: insurance\ntitle: Car\ndate:\n---\n\n# Car\n";
    assert_eq!(project.text("insurance/car.md"), note);
    let note = "---\ntype: insurance\ntitle: House fire\ndate: 2026-03-01\n---\n\n# House fire\n";
    assert_eq!(project.text("insurance/2026-03-01-house_fire.md"), note);
    assert!(!project.has("inbox/scan.md"));
}

#[test]
fn adopt_8_a_picture_in_a_document_needs_no_note() {
    let project = Project::new(
        "picture",
        &[
            ("guides/a.md", "# A\n\n![the battery](img/battery.png)\n"),
            ("guides/img/battery.png", "PNG"),
        ],
    );
    let out = project.write(&[]);
    out.shows("guides/img/battery.png is shown by guides/a.md. No note.");
    assert!(!project.has("guides/img/battery.md"));
}

/// Whether the disk keeps two names apart that differ only in capitals.
fn keeps_capitals_apart(project: &Project) -> bool {
    project.put("probe", "");
    let is_apart = !project.has("PROBE");
    fs::remove_file(project.root().join("probe")).expect("remove");
    is_apart
}

#[test]
fn adopt_9_g15_and_g34_names_that_many_disks_take_for_one_are_left() {
    let project = Project::new("pairs", &[]);
    if keeps_capitals_apart(&project) {
        project.put("notes/plan.md", "# a\n");
        project.put("notes/Plan.md", "# b\n");
        project.put("notes/geb\u{fc}hr.md", "# c\n");
        project.put("notes/gebu\u{308}hr.md", "# d\n");
        let before = snapshot(&project.0);
        let out = project.write(&[]);
        out.shows("notes/plan.md and notes/Plan.md differ only in capitals. Rename one.");
        assert!(out
            .stdout
            .contains("differ only in how a letter such as ü is stored"));
        assert!(snapshot(&project.0) == before);
    }
    // A note must not take a name that differs only in that from another file.
    let project = Project::new(
        "taken",
        &[
            ("drafts/car.md", "x"),
            ("insurance/car.pdf", "%PDF"),
            ("insurance/Car.md", "\u{0}"),
        ],
    );
    project.put(
        "lore.yaml",
        SETTINGS.replace("drafts/**", "insurance/Car.md"),
    );
    let before = snapshot(&project.0);
    let out = project.write(&[]);
    out.shows(
        "insurance/car.pdf: insurance/Car.md has the name of its note, and Lore cannot read it \
         as one.",
    );
    assert!(snapshot(&project.0) == before);
}

#[test]
fn adopt_6_and_10_a_second_run_changes_nothing() {
    let project = Project::new(
        "again",
        &[
            ("bills/2026-03-01-power.md", "# Power\n"),
            ("bills/2026-03-02-water.pdf", "%PDF"),
            ("guides/a.md", "# A\n"),
        ],
    );
    let out = project.write(&[]);
    out.shows("Not yet labelled: 1 (before this run 3).");
    let before = snapshot(&project.0);
    let out = project.write(&[]);
    out.shows("Not yet labelled: 1 (before this run 1).");
    out.shows("bills/ 2 documents, all labelled");
    assert!(
        out.stdout.ends_with("Nothing to write.\n"),
        "{}",
        out.stdout
    );
    assert!(snapshot(&project.0) == before, "the second run wrote");
}

#[test]
fn adopt_11_and_g19_pages_and_records_are_left_alone() {
    let record = "project-management/tasks/TSK-012.md";
    let project = Project::new(
        "alone",
        &[
            ("README.md", "# Read me\n"),
            ("guides/README.md", "# Guides\n"),
            (record, "# A task\n"),
            (".codeflow/project.toml", ""),
        ],
    );
    let before = snapshot(&project.0);
    let out = project.write(&[]);
    out.shows("README.md: left alone.");
    out.shows("project-management/tasks/TSK-012.md: belongs to CodeFlow, left alone.");
    let named = project.write(&[record, "--type", "note"]);
    named.shows("Nothing to write.");
    assert!(snapshot(&project.0) == before);
}

#[test]
fn adopt_12_documents_in_another_folder_are_not_moved() {
    let guide = "---\ntype: guide\ntitle: G\ndate: 2026-03-01\nstatus: ok\n---\n";
    let project = Project::new(
        "move",
        &[
            ("misc/re start.md", guide),
            ("misc/stop.md", guide),
            ("top.md", guide),
            ("guides/ok.md", "# Ok\n"),
            // Right places: a folder under also_in, a folder below it, a matter.
            ("runbooks/run.md", "# Run\n"),
            ("runbooks/old/walk.md", guide),
            ("buying-a-flat/visit.md", guide),
        ],
    );
    let out = project.write(&[]);
    out.shows("lore move 'misc/re start.md' 'guides/re start.md'");
    out.shows("lore move misc/stop.md guides/stop.md");
    out.shows("lore move top.md guides/top.md");
    assert_eq!(out.stdout.matches("lore move").count(), 3, "{}", out.stdout);
    let run = "---\ntype: guide\ntitle: Run\n---\n\n# Run\n";
    assert_eq!(project.text("runbooks/run.md"), run);
    let ok = "---\ntype: guide\ntitle: Ok\n---\n\n# Ok\n";
    assert_eq!(project.text("guides/ok.md"), ok);
    for name in [
        "misc/re start.md",
        "misc/stop.md",
        "top.md",
        "runbooks/old/walk.md",
        "buying-a-flat/visit.md",
    ] {
        assert_eq!(project.text(name), guide, "{name}");
    }
    // The check calls the same places wrong, and no others.
    let check = project.lore(&["check"]).stdout;
    assert_eq!(check.matches("belongs in guides/").count(), 3, "{check}");
    let out = project.lore(&["move", "misc/stop.md", "guides/stop.md", "--write"]);
    assert_eq!(out.code, 0, "the named call is refused: {}", out.stderr);
}

#[test]
fn adopt_12_a_folder_of_one_type_inside_that_of_another() {
    let guide = "---\ntype: guide\ntitle: G\ndate: 2026-03-01\n---\n";
    let bill = guide.replace("guide", "bill");
    let project = Project::new(
        "nested",
        &[
            ("guides/a.md", &bill),
            ("guides/bills/deep/b.md", &bill),
            ("guides/bills/c.md", guide),
        ],
    );
    project.put(
        "lore.yaml",
        "types: {guide: {folder: guides}, bill: {folder: guides/bills}}\n",
    );
    let out = project.write(&[]);
    out.shows("lore move guides/a.md guides/bills/a.md");
    assert_eq!(out.stdout.matches("lore move").count(), 1, "{}", out.stdout);
    let check = project.lore(&["check"]).stdout;
    assert_eq!(check.matches(" belongs in ").count(), 1, "{check}");
}

#[test]
fn adopt_13_only_missing_labels_are_added_at_the_end() {
    let old = "---\nstatus:   stable # mine\ntitle: 'Deploy'\n---\n\n# Another heading  \n";
    let empty = "---\ntype:\ntitle: E\ndate: 2026-01-01\n---\n";
    let project = Project::new("some", &[("guides/a.md", old), ("guides/e.md", empty)]);
    let out = project.write(&[]);
    out.shows("guides/a.md: + type: guide, date is missing (2 of 4 labels were there)");
    let new = old.replace("'Deploy'\n", "'Deploy'\ntype: guide\n");
    assert_eq!(project.text("guides/a.md"), new);
    // A label that is there without a value is not touched either.
    assert_eq!(project.text("guides/e.md"), empty);
}

#[test]
fn adopt_14_one_note_for_files_of_one_name() {
    let project = Project::new(
        "shared",
        &[
            ("insurance/car.pdf", "%PDF"),
            ("insurance/car.jpg", "JPG"),
            ("insurance/house.md", "# House\n"),
            ("insurance/house.pdf", "%PDF"),
            ("insurance/house.jpg", "JPG"),
        ],
    );
    let out = project.preview(&[]);
    out.shows("insurance/house.md is the note of insurance/house.jpg and insurance/house.pdf.");
    out.shows(
        "insurance/car.jpg and insurance/car.pdf: would write the note insurance/car.md (type \
         insurance, title \"Car\", no date)",
    );
    project.write(&[]);
    let out = project.preview(&[]);
    out.shows("insurance/car.md is the note of insurance/car.jpg and insurance/car.pdf.");
    let check = project.lore(&["check"]);
    assert!(
        !check.stdout.contains("not labelled yet"),
        "{}",
        check.stdout
    );
}

#[test]
fn adopt_15_a_dividing_line_at_the_top_is_left() {
    let text = "---\n\nA list of things\n\n---\nmore\n";
    let project = Project::new("line", &[("notes/list.md", text)]);
    let out = project.write(&[]);
    out.shows(
        "notes/list.md:1: A line --- at the very top begins the labels. Put an empty line before \
         it. Left as it is.",
    );
    assert_eq!(project.text("notes/list.md"), text);
}

#[test]
fn g3_a_note_never_takes_the_name_of_a_file() {
    let project = Project::new("exists", &[("insurance/car.pdf", "%PDF")]);
    fs::create_dir_all(project.root().join("insurance/car.md")).expect("a folder");
    let before = snapshot(&project.0);
    let out = project.write(&[]);
    out.shows(
        "insurance/car.pdf: insurance/car.md has the name of its note, and Lore cannot read it \
         as one.",
    );
    assert!(snapshot(&project.0) == before);
}

#[test]
fn g5_g12_and_g13_what_cannot_be_read_gives_2_and_the_rest_is_done() {
    let project = Project::new(
        "unread",
        &[
            ("notes/ok.md", "\u{feff}# Ok\r\n"),
            ("notes/big.md", &format!("# {}\n", "x".repeat(500))),
        ],
    );
    project.put("notes/old.md", b"caf\xe9\n");
    project.put("lore.yaml", format!("max_file_bytes: 400\n{SETTINGS}"));
    let out = project.write(&[]);
    assert_eq!(out.code, 2, "{}", out.stdout);
    out.shows("notes/old.md: not UTF-8. Save it as UTF-8. Left as it is.");
    assert!(out.stdout.contains("notes/big.md: larger than 400 bytes"));
    let new = "\u{feff}---\r\ntype: note\r\ntitle: Ok\r\n---\r\n\r\n# Ok\r\n";
    assert_eq!(project.text("notes/ok.md"), new);
    // No document grows past what Lore reads.
    let full = format!("# A\n{}\n", "x".repeat(380));
    project.put("notes/full.md", &full);
    let out = project.write(&[]);
    assert!(out
        .stdout
        .contains("notes/full.md: it would be larger than 400 bytes."));
    assert_eq!(project.text("notes/full.md"), full);
}

#[cfg(unix)]
#[test]
fn g7_and_g27_nothing_is_written_if_one_place_is_read_only() {
    use std::os::unix::fs::PermissionsExt;
    let files = [
        ("guides/a.md", "# A\n"),
        ("insurance/car.pdf", "%PDF"),
        ("notes/b.md", "# B\n"),
    ];
    let project = Project::new("read-only", &files);
    for (name, mode, cause) in [
        (
            "notes/b.md",
            0o444,
            "notes/b.md is read-only. Nothing written.",
        ),
        ("notes", 0o555, "notes/ cannot be written. Nothing written."),
        (
            "insurance",
            0o555,
            "insurance/ cannot be written. Nothing written.",
        ),
    ] {
        let path = project.root().join(name);
        let old = fs::metadata(&path).expect("metadata").permissions();
        fs::set_permissions(&path, fs::Permissions::from_mode(mode)).expect("lock");
        // The files with which Lore tries a folder change its time and size.
        let files = || {
            let mut all = snapshot(&project.0);
            for (kind, size, time, _) in all.values_mut().filter(|entry| entry.0 == "dir") {
                (*kind, *size, *time) = (String::new(), 0, None);
            }
            all
        };
        let before = files();
        let out = project.lore(&["adopt", "--write"]);
        let is_same = files() == before;
        fs::set_permissions(&path, old).expect("unlock");
        assert_eq!(out.code, 2);
        assert!(out.stderr.contains(cause), "{}", out.stderr);
        assert!(is_same, "{name}: something was written");
    }
}

#[test]
fn g9_a_saved_preview_is_written_exactly_or_not_at_all() {
    let project = Project::new("saved", &[("guides/a.md", "# A\n")]);
    let place = outside("adopt-saved-preview");
    let file = place.join("preview.json");
    let file = file.to_str().expect("a name");
    let out = project.preview(&["--save-preview", file]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    project.put("guides/b.md", "# B\n");
    let cause = "Preview is stale: guides/b.md is in this call and not in the preview.";
    project.refuses(&["--preview", file], cause);
    fs::remove_file(project.root().join("guides/b.md")).expect("remove");
    let out = project.write(&["--preview", file]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(project
        .text("guides/a.md")
        .starts_with("---\ntype: guide\n"));
}

#[cfg(unix)]
#[test]
fn g14_and_g17_nothing_outside_the_collection_is_touched() {
    use std::os::unix::fs::symlink;
    let project = Project::new("outside", &[("notes/a.md", "# A\n")]);
    write(&project.0, "other/b.md", "# B\n");
    symlink(project.0.join("other"), project.root().join("notes/shared")).expect("link");
    let out = project.write(&[]);
    out.shows("notes/shared: a link that leaves the collection. Not read.");
    let lies = "../other/b.md lies outside the collection. Nothing written.";
    project.refuses(&["notes", "../other/b.md"], lies);
    let lies = "notes/shared/b.md lies outside the collection. Nothing written.";
    project.refuses(&["notes", "notes/shared/b.md"], lies);
    let other = fs::read_to_string(project.0.join("other/b.md"));
    assert_eq!(other.expect("text"), "# B\n");
}

#[test]
fn g18_a_name_that_begins_with_a_dash() {
    let project = Project::new("dash", &[("-a.md", "# A\n")]);
    let out = project.write(&["--type", "note", "--", "-a.md"]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    assert!(project.text("-a.md").starts_with("---\ntype: note\n"));
}

#[test]
fn g21_the_record_of_another_run_comes_first() {
    let project = Project::new("record", &[("notes/a.md", "# A\n")]);
    let call = "lore move notes/a.md notes/b.md --write";
    let names: &[&str] = &["notes/a.md", "notes/b.md"];
    let record = record(
        &project.root(),
        ("move", names),
        call,
        &[("notes/b.md", false)],
    );
    project.put(".lore-unfinished.json", record.to_string());
    project.refuses(&[], call);
}

#[test]
fn g35_a_private_value_is_never_written_or_shown_again() {
    let value = ["ghp_", &"a1B2".repeat(9)].concat();
    let text = format!("# Key {value}\n");
    let project = Project::new("private", &[("notes/a.md", &text)]);
    let out = project.write(&[]);
    assert!(!out.stdout.contains(&value), "{}", out.stdout);
    out.shows("Private data: 1 place. See with: lore privacy");
    let new = format!("---\ntype: note\n---\n\n{text}");
    assert_eq!(project.text("notes/a.md"), new);
}

#[test]
fn g35_a_file_with_a_private_name_gets_no_note() {
    let key = ["ghp_", &"a1B2".repeat(9)].concat();
    let project = Project::new(
        "private-name",
        &[
            ("insurance/192.168.0.1.pdf", "%PDF"),
            ("insurance/2026-03-01-192.168.0.2.jpg", "JPG"),
            (&format!("insurance/{key}.pdf"), "%PDF"),
            ("insurance/car.pdf", "%PDF"),
        ],
    );
    let place = outside("adopt-private-name-preview");
    let file = place.join("preview.json");
    let saved = project.preview(&["--save-preview", file.to_str().expect("a name")]);
    assert_eq!(saved.code, 0, "{}", saved.stderr);
    let out = project.write(&[]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    out.shows(
        "insurance/[hidden]: its name holds private data, which a note would repeat. Rename the \
         file, then run again.",
    );
    out.shows("Added labels to 0 documents and wrote 1 note.");
    out.shows("Not yet labelled: 4 (before this run 4).");
    let saved_text = fs::read_to_string(&file).expect("the preview");
    for value in ["192.168.0.", &key] {
        for text in [&out.stdout, &out.stderr, &saved.stdout, &saved_text] {
            assert!(!text.contains(value), "{text}");
        }
    }
    let all = snapshot(&project.root());
    let is_page = |path: &&PathBuf| path.extension().is_some_and(|ending| ending == "md");
    let pages: Vec<&PathBuf> = all.keys().filter(is_page).collect();
    assert_eq!(pages.len(), 1, "{pages:?}");
    assert!(project.has("insurance/car.md"));
}

#[test]
fn g35_a_private_name_of_a_document_stands_in_no_message_and_no_preview() {
    let name = "notes/192.168.0.1.md";
    let project = Project::new("private-page", &[(name, "text\n")]);
    let place = outside("adopt-private-page-preview");
    let file = place.join("preview.json");
    let file = file.to_str().expect("a name");
    let shown = |out: &Run| {
        let all = format!("{}{}", out.stdout, out.stderr);
        assert!(!all.contains("192.168"), "{all}");
    };
    shown(&project.preview(&["--save-preview", file]));
    let saved = fs::read_to_string(file).expect("the preview");
    assert!(!saved.contains("192.168"), "{saved}");

    // The changed document makes the preview stale, without its name.
    project.put(name, "other text\n");
    let stale = project.lore(&["adopt", "--write", "--preview", file]);
    assert_eq!(stale.code, 2);
    assert!(stale.stderr.contains("Preview is stale: path#"));
    shown(&stale);

    // Its type speaks against its folder, and the refusal says why.
    project.put(name, "---\ntype: plan\n---\n");
    project.put("notes/a.md", "# A\n");
    let mixed = project.lore(&["adopt", "notes", "--type", "note"]);
    assert_eq!(mixed.code, 2);
    shown(&mixed);
    fs::remove_file(project.root().join("notes/a.md")).expect("remove");

    // The type is known here, and the title would come from the name.
    project.put(name, "text\n");
    let out = project.write(&["--preview", file]);
    assert_eq!(out.code, 0, "{}", out.stderr);
    shown(&out);
    assert_eq!(project.text(name), "---\ntype: note\n---\n\ntext\n");
}

/// A collection of the size that this command is made for. The overview must
/// stay short, and the run must not take long.
#[test]
fn a_collection_of_247_documents_stays_readable_and_quick() {
    let project = Project::new("large", &[]);
    let text = format!("# Heading\n\n{}", "Some words of a text.\n\n".repeat(200));
    let folders = ["guides", "notes", "plan", "insurance"];
    for n in 0..247 {
        project.put(&format!("{}/document-{n}.md", folders[n % 4]), &text);
    }
    let start = Instant::now();
    let out = project.preview(&[]);
    let shown = start.elapsed();
    assert_eq!(out.code, 0, "{}", out.stderr);
    let lines = out.stdout.lines().count();
    assert!(lines <= 60, "{lines} lines:\n{}", out.stdout);
    out.shows("and 175 more, shown with --all");
    let start = Instant::now();
    let out = project.write(&[]);
    let written = start.elapsed();
    out.shows("Labels added to 185 documents, 185 still lack required labels (date, status).");
    println!("247 documents: shown in {shown:?}, 185 written in {written:?}, {lines} lines");
    // Wide limits, as other programs share the computer.
    assert!(shown < Duration::from_secs(20), "{shown:?}");
    assert!(written < Duration::from_secs(120), "{written:?}");
}

#[test]
fn adopt_5_summary_names_remaining_required_labels_and_codeflow_knows_plan() {
    let root = common::scratch("adopt-codeflow-plan");
    write(&root, "lore.yaml", "extends: codeflow\n");
    write(
        &root,
        "docs/plan/release-plan.md",
        "# Release plan\n\nGoals.\n",
    );
    let out = common::lore([
        "adopt".as_ref(),
        root.join("docs/plan/release-plan.md").as_os_str(),
        "--write".as_ref(),
    ]);
    assert_eq!(out.code, 0, "{}{}", out.stdout, out.stderr);
    // `codeflow` knows `docs/plan/` beside `docs/plans/`, so it is sure without `--type`.
    assert!(
        out.stdout.contains("docs/plan/ 1 document -> plan (sure)"),
        "{}",
        out.stdout
    );
    assert!(
        out.stdout.contains(
            "Labels added to 1 document, 1 still lacks required labels (date, progress)."
        ),
        "{}",
        out.stdout
    );
}
