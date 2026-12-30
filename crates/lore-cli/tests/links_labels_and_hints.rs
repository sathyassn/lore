//! What `lore check` reports about files that labels name, and which links it
//! lists without stopping. Each test carries the number of its case in the
//! list of cases for `lore check`.

mod common;

use std::path::{Path, PathBuf};

use common::{check, doc, scratch, write, CONFIG};

/// The standard settings and the three labels that name files.
fn settings() -> String {
    let labels = "labels:\n  about: {form: path}\n  resource: {form: path}\n  \
                  replaced_by: {form: path}\n";
    let more = "always_optional: [about, resource, replaced_by]\n";
    format!("{}{more}", CONFIG.replacen("labels:\n", labels, 1))
}

/// Every finding about links, as `path:line code target`.
fn reported(root: &Path) -> Vec<String> {
    let out = check(root, &["--format", "json"]);
    assert!(out.stderr.is_empty(), "{}", out.stderr);
    let report: serde_json::Value = serde_json::from_str(&out.stdout).expect("a JSON report");
    report["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .filter(|f| f["check"] == "links")
        .map(|f| {
            format!(
                "{}:{} {} {}",
                f["path"].as_str().expect("path"),
                f["line"],
                f["code"].as_str().expect("code"),
                f["target"].as_str().unwrap_or("-")
            )
        })
        .collect()
}

/// A tree of documents, each with more `labels` from line 9 on, beside the
/// other `files`.
fn labelled(name: &str, docs: &[(&str, &str)], files: &[&str]) -> PathBuf {
    let root = scratch(name);
    write(&root, "lore.yaml", settings());
    for (path, labels) in docs {
        let text = doc("# Page\n").replacen("\n---\n", &format!("\n{labels}\n---\n"), 1);
        write(&root, path, text);
    }
    for path in files {
        write(&root, path, "content");
    }
    root
}

/// Every finding about links, as `path:line code number`, and the exit code: 0
/// shows that all of them are hints.
fn listed(root: &Path) -> (Vec<String>, i32) {
    let out = check(root, &["--format", "json"]);
    let report: serde_json::Value = serde_json::from_str(&out.stdout).expect("a JSON report");
    let hints = report["findings"]
        .as_array()
        .expect("findings")
        .iter()
        .filter(|f| f["check"] == "links")
        .map(|f| {
            format!(
                "{}:{} {} {}",
                f["path"].as_str().expect("path"),
                f["line"],
                f["code"].as_str().expect("code"),
                f["matches"]
            )
        })
        .collect();
    (hints, out.code)
}

#[test]
fn check_31_marks_in_a_page_are_counted_and_not_checked() {
    let root = scratch("links-31-marks");
    write(&root, "lore.yaml", settings());
    write(
        &root,
        "README.md",
        doc("[[setup]]\n[[setup#^a1b2]] [[setup#Steps]]\n[[#^c3d4]]\n"),
    );
    write(&root, "setup.md", doc("## Steps\n\n[[README#^e5f6]]\n"));
    assert_eq!(
        listed(&root),
        (
            vec!["README.md:12 block-marks-not-checked 3".to_string()],
            0
        )
    );
}

#[cfg(unix)]
#[test]
fn rule_g14_a_symbolic_link_out_of_the_collection_is_listed_once() {
    use std::os::unix::fs::symlink;

    let base = scratch("links-g14-listed");
    let root = base.join("docs");
    write(&base, "shared/a.md", "# A\n\n[broken](gone.md)\n");
    write(&root, "guides/page.md", doc(""));
    write(&root, "README.md", doc("[a](guides/page.md)\n"));
    write(
        &root,
        "lore.yaml",
        format!("{}exclude: ['drafts/**']\n", settings()),
    );
    symlink(base.join("shared"), root.join("guides/shared")).unwrap();
    symlink("page.md", root.join("guides/inside.md")).unwrap();
    symlink("nowhere.md", root.join("guides/to-nothing.md")).unwrap();
    write(&root, "drafts/a.txt", "content");
    symlink(base.join("shared"), root.join("drafts/shared")).unwrap();
    assert_eq!(
        listed(&root),
        (
            vec!["guides/shared:null symlink-leaves-collection null".to_string()],
            0
        )
    );
}

#[test]
fn check_41_links_to_a_replaced_document() {
    let root = scratch("links-41");
    write(&root, "lore.yaml", settings());
    let replaced = doc("[itself](old.md)\n").replacen("\n---\n", "\nreplaced_by: new.md\n---\n", 1);
    write(&root, "old.md", replaced);
    write(&root, "new.md", doc("It replaces [the old one](old.md).\n"));
    write(
        &root,
        "README.md",
        doc("[a](old.md) [[old]] [b](new.md) [c](guide.md)\n"),
    );
    write(&root, "guide.md", doc("[a](old.md)\n"));
    assert_eq!(
        listed(&root),
        (vec!["old.md:null links-to-replaced 3".to_string()], 0)
    );
}

#[test]
fn check_41_table_row_linking_successor_is_not_reported_as_replaced() {
    let root = scratch("links-41-table-map");
    write(
        &root,
        "lore.yaml",
        "extends: codeflow\nenforce: block\nchecks: {orphans: off}\n",
    );
    write(
        &root,
        "docs/decisions/ADR-0001-old.md",
        "---\ntype: decision\nid: ADR-0001\ntitle: Old\ndate: 2026-12-01\nstatus: superseded\nsuperseded_by: ADR-0002\n---\n\n# Old\n\n## Context\n\nA.\n\n## Decision\n\nB.\n\n## Consequences\n\nC.\n",
    );
    write(
        &root,
        "docs/decisions/ADR-0002-new.md",
        "---\ntype: decision\nid: ADR-0002\ntitle: New\ndate: 2026-12-10\nstatus: accepted\n---\n\n# New\n\n## Context\n\nA.\n\n## Decision\n\nB.\n\n## Consequences\n\nC.\n",
    );
    // Inline link, reference-style link, and navigable HTML `<a>` link in table
    // rows that also hold a real link to the successor itself -> 0 reports.
    write(
        &root,
        "docs/references/map.md",
        "---\ntype: reference\ntitle: Map\ndate: 2026-12-10\nstatus: stable\n---\n\n# Map\n\n| Area | Decision | Successor |\n|---|---|---|\n| Inline | [ADR-0001](../decisions/ADR-0001-old.md) | [ADR-0002](../decisions/ADR-0002-new.md) |\n| Ref | [ADR-0001][old] | [ADR-0002][new] |\n| HtmlA | [ADR-0001](../decisions/ADR-0001-old.md) | <a href=\"../decisions/ADR-0002-new.md\">ADR-0002</a> |\n\n[old]: ../decisions/ADR-0001-old.md\n[new]: ../decisions/ADR-0002-new.md\n",
    );
    assert_eq!(listed(&root), (Vec::<String>::new(), 0));

    // Plain-text mention (`ADR-0002`), plain filename (`ADR-0002-new.md`), a
    // prose link, a reference definition also used in prose, rows where the
    // successor is only embedded as an image or media resource (inline, wiki,
    // HTML img, inline SVG image, HTML video src, or reference image), an inner
    // link inside image alternative text, an empty, blank, or hidden HTML
    // `<a>`, a link whose label holds any hidden child element, and an empty
    // Markdown link are all still reported (20 links).
    write(&root, "docs/references/photo.png", "png");
    write(
        &root,
        "docs/references/map.md",
        "---\ntype: reference\ntitle: Map\ndate: 2026-12-10\nstatus: stable\n---\n\n# Map\n\nProse link to [ADR-0001](../decisions/ADR-0001-old.md) and [ADR-0001][ref-both].\n\n| Area | Decision | Successor |\n|---|---|---|\n| Real | [ADR-0001](../decisions/ADR-0001-old.md) | [ADR-0002](../decisions/ADR-0002-new.md) |\n| TextId | [ADR-0001](../decisions/ADR-0001-old.md) | ADR-0002 |\n| TextFile | [ADR-0001](../decisions/ADR-0001-old.md) | ADR-0002-new.md |\n| RefBoth | [ADR-0001][ref-both] | [ADR-0002](../decisions/ADR-0002-new.md) |\n| ImgInline | [ADR-0001](../decisions/ADR-0001-old.md) | ![ADR-0002](../decisions/ADR-0002-new.md) |\n| ImgWiki | [ADR-0001](../decisions/ADR-0001-old.md) | ![[ADR-0002-new]] |\n| ImgHtml | [ADR-0001](../decisions/ADR-0001-old.md) | <img src=\"../decisions/ADR-0002-new.md\"> |\n| ImgSvg | [ADR-0001](../decisions/ADR-0001-old.md) | <svg><image href=\"../decisions/ADR-0002-new.md\"/></svg> |\n| MediaHtml | [ADR-0001](../decisions/ADR-0001-old.md) | <video src=\"../decisions/ADR-0002-new.md\"></video> |\n| ImgRef | [ADR-0001](../decisions/ADR-0001-old.md) | ![ADR-0002][img-new] |\n| ImgAltLink | [ADR-0001](../decisions/ADR-0001-old.md) | ![see [ADR-0002](../decisions/ADR-0002-new.md)](photo.png) |\n| EmptyHtmlA | [ADR-0001](../decisions/ADR-0001-old.md) | <a href=\"../decisions/ADR-0002-new.md\"></a> |\n| BlankHtmlA | [ADR-0001](../decisions/ADR-0001-old.md) | <a href=\"../decisions/ADR-0002-new.md\">   </a> |\n| HiddenHtmlA | [ADR-0001](../decisions/ADR-0001-old.md) | <a hidden href=\"../decisions/ADR-0002-new.md\">ADR-0002</a> |\n| HiddenValHtmlA | [ADR-0001](../decisions/ADR-0001-old.md) | <a href=\"../decisions/ADR-0002-new.md\" hidden=\"hidden\">ADR-0002</a> |\n| HiddenChildHtmlA | [ADR-0001](../decisions/ADR-0001-old.md) | <a href=\"../decisions/ADR-0002-new.md\"><span hidden>ADR-0002</span></a> |\n| HiddenChildMd | [ADR-0001](../decisions/ADR-0001-old.md) | [<span hidden>ADR-0002</span>](../decisions/ADR-0002-new.md) |\n| HiddenNestedHtmlA | [ADR-0001](../decisions/ADR-0001-old.md) | <a href=\"../decisions/ADR-0002-new.md\"><span hidden><span>x</span>ADR-0002</span></a> |\n| HiddenAndTextHtmlA | [ADR-0001](../decisions/ADR-0001-old.md) | <a href=\"../decisions/ADR-0002-new.md\"><span hidden>x</span>ADR-0002</a> |\n| EmptyMdLink | [ADR-0001](../decisions/ADR-0001-old.md) | [](../decisions/ADR-0002-new.md) |\n\n[ref-both]: ../decisions/ADR-0001-old.md\n[img-new]: ../decisions/ADR-0002-new.md\n",
    );
    assert_eq!(
        listed(&root),
        (
            vec!["docs/decisions/ADR-0001-old.md:null links-to-replaced 20".to_string()],
            0
        )
    );
}

#[test]
fn check_8_a_note_names_a_file_that_is_gone() {
    let root = labelled(
        "links-8-gone",
        &[
            ("cars/car.md", "resource: car.pdf"),
            (
                "cars/both.md",
                "resource:\n  - bill.pdf\n  - lost.pdf\n  - \"../scan #2 100%.pdf\"",
            ),
            ("cars/folder.md", "resource: papers"),
            ("cars/web.md", "resource: https://example.com/car.pdf"),
            ("cars/top.md", "about: /cars/car.md"),
            ("cars/lost.md", "about: van.md"),
        ],
        &["cars/bill.pdf", "cars/papers/a.pdf", "scan #2 100%.pdf"],
    );
    assert_eq!(
        reported(&root),
        [
            "cars/both.md:11 broken-link lost.pdf",
            "cars/car.md:9 broken-link car.pdf",
            "cars/folder.md:9 broken-link papers",
            "cars/lost.md:9 broken-link van.md",
        ]
    );
}

#[test]
fn check_8_two_notes_name_one_file() {
    let root = labelled(
        "links-8-two",
        &[
            ("a.md", "resource: papers/car.pdf"),
            ("b.md", "resource: papers/bill.pdf"),
            ("papers/c.md", "resource:\n  - other.pdf\n  - ./car.pdf"),
            // Many documents may be about one page.
            ("d.md", "about: a.md"),
            ("e.md", "about: a.md"),
        ],
        &["papers/car.pdf", "papers/bill.pdf", "papers/other.pdf"],
    );
    assert_eq!(
        reported(&root),
        ["papers/c.md:11 file-with-two-notes ./car.pdf"]
    );
}

#[test]
fn check_40_a_successor_that_is_missing_or_leads_back() {
    let root = labelled(
        "links-40",
        &[
            ("gone.md", "replaced_by: from-2028.md"),
            ("one.md", "replaced_by: two.md"),
            ("two.md", "replaced_by: one.md"),
            ("x/a.md", "replaced_by: b.md"),
            ("x/b.md", "replaced_by: ../x/c.md"),
            ("x/c.md", "replaced_by: a.md"),
            // It leads into the circle but is not part of it.
            ("x/before.md", "replaced_by: a.md"),
            ("self.md", "replaced_by: self.md"),
            ("old.md", "replaced_by: new.md"),
            ("new.md", "about: old.md"),
        ],
        &[],
    );
    assert_eq!(
        reported(&root),
        [
            "gone.md:9 broken-link from-2028.md",
            "one.md:9 replacement-circle two.md",
            "self.md:9 replacement-circle self.md",
            "two.md:9 replacement-circle one.md",
            "x/a.md:9 replacement-circle x/b.md",
            "x/b.md:9 replacement-circle x/c.md",
            "x/c.md:9 replacement-circle x/a.md",
        ]
    );
}
