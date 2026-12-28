//! What `lore check` reports about links. Each test carries the number of its
//! case in the list of cases for `lore check`.

mod common;

use std::path::Path;

use common::{check, doc, fixtures, scratch, write, CONFIG};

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

/// A tree whose README holds `text` from line 11 on, beside the other `files`.
fn tree(name: &str, text: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
    let root = scratch(name);
    write(&root, "lore.yaml", CONFIG);
    write(&root, "README.md", doc(text));
    for (path, body) in files {
        if path.ends_with(".md") {
            write(&root, path, doc(body));
        } else {
            write(&root, path, body);
        }
    }
    root
}

const NOTHING: [&str; 0] = [];

#[test]
fn check_25_a_heading_has_the_name_that_the_link_uses() {
    let root = tree("links-25", "## Try it\n\n[a](#try_it) [b](#try-it)\n", &[]);
    assert_eq!(reported(&root), ["README.md:13 broken-anchor #try_it"]);
}

#[test]
fn check_26_names_written_in_the_text() {
    let page = "## Set up {#setup}\n\n<a id=\"old\"></a>\n\n<a name=\"older\"></a>\n\n\
                <h2 id=\"top\">Top</h2>\n\n```\n<a id=\"code\">\n```\n";
    let root = tree(
        "links-26",
        "[a](page.md#setup) [b](page.md#old) [c](page.md#older) [d](page.md#top)\n\
         [[page#setup]] [[page#old]]\n[code](page.md#code)\n",
        &[("page.md", page)],
    );
    assert_eq!(reported(&root), ["README.md:13 broken-anchor page.md#code"]);
}

#[test]
fn check_27_repeated_headings_and_umlauts_in_both_forms() {
    // The heading stands once with `ü` as one character and once as two.
    let root = tree(
        "links-27",
        "## Setup\n\n## Setup\n\n[a](#setup) [b](#setup-1) [c](#setup-2)\n\
         [d](one.md#gr%C3%BC%C3%9Fe) [e](one.md#gru%CC%88%C3%9Fe) [f](one.md#grüße)\n\
         [g](two.md#gr%C3%BC%C3%9Fe) [h](two.md#gru%CC%88%C3%9Fe) [[two#Grüße]]\n",
        &[("one.md", "## Grüße\n"), ("two.md", "## Gru\u{308}ße\n")],
    );
    assert_eq!(reported(&root), ["README.md:15 broken-anchor #setup-2"]);
}

#[test]
fn check_28_page_names_without_regard_to_capitals() {
    let root = tree(
        "links-28",
        "[[home]] [[PLAN]] [[photo.png]]\n[[notes/home]]\n",
        &[
            ("notes/Home.md", ""),
            ("Plan.md", ""),
            ("Photo.PNG", "picture"),
        ],
    );
    assert_eq!(reported(&root), NOTHING);

    // Two files fit: the exact spelling decides, and without one it stops.
    let root = tree(
        "links-28-two",
        "[[Home]] [[HOME]]\n[[home]]\n",
        &[("a/Home.md", ""), ("b/HOME.md", "")],
    );
    assert_eq!(reported(&root), ["README.md:12 wikilink-ambiguous home"]);
}

#[test]
fn check_29_a_page_comes_before_a_picture_of_the_same_name() {
    let root = tree(
        "links-29",
        "[[plan#Steps]] ![[plan.png]] [[dial]]\n[[plan#None]]\n",
        &[
            ("plan.md", "## Steps\n"),
            ("plan.png", "picture"),
            ("dial.png", "picture"),
        ],
    );
    assert_eq!(reported(&root), ["README.md:12 broken-anchor plan#None"]);
}

#[test]
fn check_30_a_bar_in_a_table_and_a_point_in_a_name() {
    let root = tree(
        "links-30",
        "| Page |\n|---|\n| [[Setup\\|how to begin]] |\n| [[Gone\\|text]] |\n\n[[Release 1.2]]\n",
        &[("Setup.md", ""), ("Release 1.2.md", "")],
    );
    assert_eq!(reported(&root), ["README.md:14 wikilink-unresolved Gone"]);
}

#[test]
fn check_31_the_heading_of_a_page() {
    let root = tree(
        "links-31",
        "## Here\n\n[[Setup#First steps]] [[Setup#first-steps]] [[Setup#Part#First steps]]\n\
         [[Setup#^a1b2]] [[#Here]]\n[[Setup#Second steps]]\n[[#There]]\n",
        &[("Setup.md", "## Part\n\n### First *steps*\n")],
    );
    assert_eq!(
        reported(&root),
        [
            "README.md:15 broken-anchor Setup#Second steps",
            "README.md:16 broken-anchor #There",
            "README.md:14 block-marks-not-checked -",
        ]
    );
}

#[test]
fn check_32_a_page_that_the_settings_exclude() {
    let root = tree(
        "links-32",
        "[[Old page]] [[Plan]]\n[[Older page]]\n",
        &[
            ("drafts/Old page.md", ""),
            ("drafts/Plan.md", ""),
            ("Plan.md", ""),
        ],
    );
    write(
        &root,
        "lore.yaml",
        format!("{CONFIG}exclude: ['drafts/**']\n"),
    );
    assert_eq!(
        reported(&root),
        ["README.md:12 wikilink-unresolved Older page"]
    );
}

#[test]
fn check_33_a_number_in_brackets_is_an_ordinary_link() {
    let root = tree(
        "links-33",
        "Text [[1]](notes.md) and [[2]][source] and ![[3]](dial.png).\n\
         Gone [[4]](gone.md)\nand [[5]][lost].\nA name [[6]][nowhere].\n\n\
         [source]: notes.md\n[lost]: lost.md\n",
        &[("notes.md", ""), ("dial.png", "picture")],
    );
    assert_eq!(
        reported(&root),
        [
            "README.md:12 broken-link gone.md",
            "README.md:14 wikilink-unresolved 6",
            "README.md:17 broken-link lost.md",
        ]
    );
}

#[test]
fn check_34_a_blank_breaks_the_link() {
    let root = tree(
        "links-34",
        "See [[1]] (notes.md).\nSee [[notes]] (notes.md) and [[2]] (twice).\n",
        &[("notes.md", "")],
    );
    assert_eq!(
        reported(&root),
        [
            "README.md:11 space-breaks-link [[1]] (notes.md)",
            "README.md:12 wikilink-unresolved 2",
        ]
    );
}

#[test]
fn check_35_exactly_the_broken_link_of_every_kind() {
    let root = fixtures().join("links/every-kind");
    assert_eq!(
        reported(&root),
        [
            "README.md:12 broken-link guides/tiemr.md",
            "README.md:13 broken-anchor #every-kind",
            "README.md:14 broken-anchor guides/timer.md#set_the_time",
            "README.md:15 broken-link pictures/clock.png",
            "README.md:16 broken-link papers/clock.pdf",
            "README.md:17 link-escapes-root ../../../Cargo.tolm",
            "README.md:18 broken-link guides/timer.md/",
            "README.md:20 undefined-reference never defined",
            "README.md:21 wikilink-unresolved clock",
            "README.md:22 broken-anchor timer#Set the date",
            "README.md:23 wikilink-unresolved clock.png",
            "README.md:24 broken-link guides/clock.md",
            "README.md:25 broken-link guides/dial.md",
            "README.md:26 broken-link pictures/dial.png",
            "README.md:29 broken-link guides/watch.md",
        ]
    );
}

#[test]
fn check_35_brackets_that_are_no_link_are_not_reported() {
    let root = tree(
        "links-35-text",
        "Take row[0][1], [a][b][c], [x] and [y], [done][^1].\n\n`[text][name]`\n\n[^1]: A note.\n",
        &[],
    );
    assert_eq!(reported(&root), NOTHING);
}

#[test]
fn check_44_a_file_elsewhere_in_the_repository() {
    let base = scratch("links-44");
    let root = base.join("docs");
    write(&base, ".git/HEAD", "ref\n");
    write(&base, "src/main.rs", "fn main() {}\n");
    write(&root, "lore.yaml", CONFIG);
    write(
        &root,
        "guides/setup.md",
        doc(
            "[file](../../src/main.rs) [line](../../src/main.rs#L1) [folder](../../src/)\n\
             [back](../../docs/README.md)\n\
             [gone](../../src/lib.rs)\n\
             [slash](../../src/main.rs/)\n\
             [capitals](../../src/Main.rs)\n\
             [further](../../../links-44/src/main.rs)\n",
        ),
    );
    write(&root, "README.md", doc("[a](guides/setup.md)\n"));
    assert_eq!(
        reported(&root),
        [
            "guides/setup.md:13 link-escapes-root ../../src/lib.rs",
            "guides/setup.md:14 link-escapes-root ../../src/main.rs/",
            "guides/setup.md:15 link-escapes-root ../../src/Main.rs",
            // The way leads out of the repository and back in.
            "guides/setup.md:16 link-escapes-root ../../../links-44/src/main.rs",
        ]
    );
}

#[test]
fn check_46_a_closing_slash_in_every_folder() {
    for with_link in [false, true] {
        let root = tree(
            &format!("links-46-{with_link}"),
            "[file](guide.md) [folder](notes/)\n[slash](guide.md/)\n[dot](guide.md/.)\n",
            &[("guide.md", ""), ("notes/a.md", "")],
        );
        if with_link {
            #[cfg(unix)]
            std::os::unix::fs::symlink("guide.md", root.join("alias.md")).unwrap();
        }
        assert_eq!(
            reported(&root),
            [
                "README.md:12 broken-link guide.md/",
                "README.md:13 broken-link guide.md/.",
            ],
            "with a symbolic link in the folder: {with_link}"
        );
    }
}

#[cfg(unix)]
#[test]
fn rule_g14_a_symbolic_link_out_of_the_collection_is_not_followed() {
    let base = scratch("links-g14");
    let root = base.join("docs");
    write(&base, ".git/HEAD", "ref\n");
    write(&base, "shared/a.md", "# A\n\n[broken](gone.md)\n");
    write(&root, "lore.yaml", CONFIG);
    write(&root, "README.md", doc("[a](shared/a.md)\n"));
    std::os::unix::fs::symlink(base.join("shared"), root.join("shared")).unwrap();
    assert_eq!(
        reported(&root),
        [
            "README.md:11 link-escapes-root shared/a.md",
            "shared:null symlink-leaves-collection -",
        ]
    );
}
