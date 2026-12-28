//! Website addresses in links, as `lore check` reports them. Each test carries
//! the number of its case in the list of cases for `lore check`.

mod common;

use std::path::{Path, PathBuf};

use common::{check, doc, lore, scratch, write, AS_OF, CONFIG};

/// The settings of the cases 13 to 18.
const CSS: &str = "addresses:
  - {begins: /docs, folder: web, index: index.md}
  - {begins: /docs/css, folder: web/css, lower_case: true, index: index.md, replace: {':': _colon_}}
  - {begins: docs.example.org/css, folder: web/css, lower_case: true, index: index.md}
";

/// The second of these settings alone.
const ONLY_CSS: &str = "addresses:
  - {begins: /docs/css, folder: web/css, lower_case: true, index: index.md}
";

/// A collection without orphans whose `guide.md` holds `text` from line 11 on.
fn collection(name: &str, settings: &str, text: &str, docs: &[(&str, &str)]) -> PathBuf {
    let root = scratch(name);
    let common = CONFIG.replacen("orphans: stop", "orphans: off", 1);
    write(&root, "lore.yaml", format!("{common}{settings}"));
    write(&root, "guide.md", doc(text));
    for (path, body) in docs {
        write(&root, path, doc(body));
    }
    root
}

/// The exit code and the lines of the report below the totals.
fn report(root: &Path) -> (i32, Vec<String>) {
    let out = check(root, &[]);
    assert!(out.stderr.is_empty(), "{}", out.stderr);
    let lines = out.stdout.lines().skip(1).map(str::to_string);
    (out.code, lines.collect())
}

const COLOR: (&str, &str) = ("web/css/color/index.md", "## Syntax\n");
const NOTHING: (i32, Vec<String>) = (0, Vec::new());

#[test]
fn check_13_a_mapped_address_leads_to_its_file() {
    let root = collection(
        "addresses-13",
        CSS,
        "[a](/docs/css/Color) [b](/docs/css/Color?from=menu) [c](/docs/css/Co%6Cor)\n\
         [d](/docs/css/:hover) [e](/docs/css/Color/#syntax) ![f](/docs/css/dial.png)\n\
         <a href=\"/docs/css/Color\">g</a> [h][x]\n\n[x]: /docs/css/Color\n",
        &[COLOR, ("web/css/_colon_hover/index.md", "")],
    );
    write(&root, "web/css/dial.png", "picture");
    assert_eq!(report(&root), NOTHING);
}

#[test]
fn check_13_a_mapped_link_saves_its_document_from_being_an_orphan() {
    let root = collection(
        "addresses-13-orphan",
        CSS,
        "[a](/docs/css/Color) [me](guide.md)\n",
        &[COLOR],
    );
    write(&root, "README.md", doc("[guide](guide.md)\n"));
    let settings = CONFIG.to_string() + CSS;
    write(&root, "lore.yaml", settings);
    assert_eq!(report(&root), NOTHING);
}

#[test]
fn check_14_the_file_or_its_heading_is_missing() {
    let root = collection(
        "addresses-14",
        ONLY_CSS,
        "[a](/docs/css/Colour)\n[b](/docs/css/Color#values)\n[c](/docs/css/dial.png)\n",
        &[COLOR],
    );
    assert_eq!(
        report(&root),
        (
            1,
            vec![
                "stops   guide.md:11: /docs/css/Colour not found (looked for \
                 web/css/colour/index.md). Correct the address, or remove the link."
                    .to_string(),
                "stops   guide.md:12: /docs/css/Color#values leads to no heading or name of this \
                 form in web/css/color/index.md. Write the heading as it is."
                    .to_string(),
                "stops   guide.md:13: /docs/css/dial.png not found (looked for \
                 web/css/dial.png). Correct the address, or remove the link."
                    .to_string(),
            ]
        )
    );
}

#[test]
fn check_15_a_beginning_counts_up_to_a_whole_part() {
    let root = collection(
        "addresses-15",
        ONLY_CSS,
        "[a](/docs/cssom/View)\n",
        &[COLOR],
    );
    assert_eq!(report(&root), NOTHING);
}

#[test]
fn check_16_the_longer_beginning_counts_in_any_order() {
    let turned = "addresses:
  - {begins: /docs/css, folder: web/css, lower_case: true, index: index.md}
  - {begins: /docs, folder: web, index: index.md}
";
    for (name, settings) in [("addresses-16", CSS), ("addresses-16-turned", turned)] {
        let root = collection(name, settings, "[a](/docs/css/Colour)\n", &[COLOR]);
        let (code, lines) = report(&root);
        assert_eq!(code, 1);
        assert_eq!(
            lines,
            ["stops   guide.md:11: /docs/css/Colour not found (looked for \
              web/css/colour/index.md, setting /docs/css). Correct the address, or remove the link."]
        );
    }
}

#[test]
fn check_17_an_address_that_leaves_the_collection() {
    let base = scratch("addresses-17-around");
    write(&base, "private.md", "# Private\n");
    let root = collection(
        "addresses-17-around/collection",
        CSS,
        "[a](/docs/css/../../../private.md)\n[b](/docs/css/%2E%2E/%2e%2e/../private.md)\n",
        &[COLOR],
    );
    let (code, lines) = report(&root);
    assert_eq!(code, 1);
    assert_eq!(
        lines,
        [
            "stops   guide.md:11: /docs/css/../../../private.md leaves the collection. Correct \
             the address.",
            "stops   guide.md:12: /docs/css/%2E%2E/%2e%2e/../private.md leaves the collection. \
             Correct the address.",
        ]
    );
}

#[cfg(unix)]
#[test]
fn check_17_a_mapped_folder_that_is_a_symbolic_link_outwards() {
    let base = scratch("addresses-17-link");
    write(&base, "elsewhere/color/index.md", "# Color\n");
    let root = collection(
        "addresses-17-link/collection",
        ONLY_CSS,
        "[a](/docs/css/Color)\n",
        &[("web/a.md", "")],
    );
    std::os::unix::fs::symlink(base.join("elsewhere"), root.join("web/css")).unwrap();
    let (code, lines) = report(&root);
    assert_eq!(code, 1);
    assert_eq!(
        lines[0],
        "stops   guide.md:11: /docs/css/Color leaves the collection. Correct the address."
    );
}

/// The place behind the two symbolic links lies in the collection, but only a
/// folder outside says so.
#[cfg(unix)]
#[test]
fn check_17_a_path_that_leaves_and_comes_back_through_symbolic_links() {
    use std::os::unix::fs::symlink;

    let base = scratch("addresses-17-back");
    let root = collection(
        "addresses-17-back/collection",
        ONLY_CSS,
        "[a](/docs/css/Color)\n[b](web/css/color/index.md)\n[c](near/color/index.md)\n\
         [d](whole/color/index.md)\n",
        &[("real/color/index.md", "")],
    );
    // web/css -> ../../elsewhere/back -> ../collection/real
    std::fs::create_dir_all(base.join("elsewhere")).unwrap();
    std::fs::create_dir_all(root.join("web")).unwrap();
    symlink("../collection/real", base.join("elsewhere/back")).unwrap();
    symlink("../../elsewhere/back", root.join("web/css")).unwrap();
    // These two pass only folders above the collection, which hold no link.
    symlink("../collection/real", root.join("near")).unwrap();
    let real = std::fs::canonicalize(root.join("real")).unwrap();
    symlink(real, root.join("whole")).unwrap();
    let (code, lines) = report(&root);
    assert_eq!(code, 1);
    let stops: Vec<&String> = lines.iter().filter(|l| l.starts_with("stops")).collect();
    assert_eq!(
        stops,
        [
            "stops   guide.md:11: /docs/css/Color leaves the collection. Correct the address.",
            "stops   guide.md:12: web/css/color/index.md leaves the collection, and its \
             repository has no such file. Correct the address.",
        ]
    );
}

#[test]
fn check_17_a_replacement_stays_in_the_folder_of_its_entry() {
    let entry = |more: &str| {
        format!("addresses:\n  - begins: /docs/css\n    folder: web/css\n    {more}\n")
    };
    let text = "[a](/docs/css/::/private)\n";
    let docs = [COLOR, ("web/private.md", "")];
    for (name, more) in [
        ("dots", "replace: {'::': '..'}"),
        ("slash", "replace: {':': 'a/b'}"),
        ("backslash", "replace: {':': 'a\\b'}"),
        ("index", "index: ../private.md"),
        ("index-dots", "index: '..'"),
    ] {
        let root = collection(&format!("addresses-17-{name}"), &entry(more), text, &docs);
        let out = check(&root, &[]);
        assert_eq!(out.code, 2, "{name}: {}", out.stdout);
        assert!(out.stderr.contains("lore.yaml"), "{}", out.stderr);
        assert!(out.stderr.contains("folder of the entry"), "{}", out.stderr);
    }

    // Two points only come together in the address.
    let settings = entry("replace: {':': '.'}");
    let root = collection("addresses-17-two-points", &settings, text, &docs);
    let (code, lines) = report(&root);
    assert_eq!((code, lines.len()), (1, 1), "{lines:?}");
    assert!(
        lines[0].starts_with("stops   guide.md:11: /docs/css/::/private not found (looked for "),
        "{lines:?}"
    );
}

#[test]
fn check_17_a_full_address_that_climbs_above_the_top_of_its_site() {
    let root = collection(
        "addresses-17-top",
        CSS,
        "[a](https://docs.example.org/other/../../css/Color)\n\
         [b](https://docs.example.org/other/../css/Color)\n\
         [c](https://example.org/other/../../css/Color)\n",
        &[COLOR],
    );
    let expected = vec![
        "stops   guide.md:11: https://docs.example.org/other/../../css/Color leaves the \
         collection. Correct the address."
            .to_string(),
    ];
    assert_eq!(report(&root), (1, expected));
}

#[test]
fn check_18_the_usual_port_names_the_same_site() {
    let text = "[a](https://docs.example.org:443/css/Colour)\n\
                [b](http://docs.example.org:80/css/Colour)\n\
                [c](https://docs.example.org:8443/css/Colour)\n\
                [d](https://docs.example.org:80/css/Colour)\n";
    let with_port = CSS.replace("docs.example.org/css", "https://docs.example.org:443/css");
    for (name, settings) in [("plain", CSS), ("with-port", &with_port)] {
        let root = collection(&format!("addresses-18-{name}"), settings, text, &[COLOR]);
        let (code, lines) = report(&root);
        assert_eq!((code, lines.len()), (1, 2), "{lines:?}");
        assert!(lines[0].starts_with("stops   guide.md:11: "), "{lines:?}");
        assert!(lines[1].starts_with("stops   guide.md:12: "), "{lines:?}");
    }
}

#[test]
fn check_19_an_address_with_a_user_part_is_counted_and_the_part_not_shown() {
    let text = "[a](https://reader@docs.example.org/css/Color)\n\
                [b](//reader:word@docs.example.org:443/css/Colour#syntax)\n\
                [c](https://reader@docs.example.org/a/../../css/Color)\n\
                [d](https://reader@example.org/css/Color)\n";
    let settings =
        format!("{CSS}privacy: {{allow_emails: ['*@docs.example.org', '*@example.org']}}\n");
    let root = collection("addresses-19-user", &settings, text, &[COLOR]);
    let out = check(&root, &[]);
    assert_eq!(out.code, 0, "{}", out.stdout);
    let lines: Vec<&str> = out.stdout.lines().skip(1).collect();
    assert_eq!(
        lines,
        [
            "listed  guide.md:11: 3 links begin with docs.example.org/ and were not checked, \
             because a user name stands in front of the host. Remove it."
        ]
    );
    let json = check(&root, &["--format", "json"]);
    assert!(json.stdout.contains("addresses-not-checked"));
    assert!(!json.stdout.contains("reader"), "{}", json.stdout);

    // The report names the beginning of an entry, so it holds no user name.
    let settings = CSS.replace("docs.example.org", "reader@docs.example.org");
    let root = collection("addresses-19-user-set", &settings, text, &[COLOR]);
    let out = check(&root, &[]);
    assert_eq!(out.code, 2, "{}", out.stdout);
    assert!(!out.stderr.contains("reader"), "{}", out.stderr);
}

#[test]
fn check_15_an_encoded_slash_is_no_border_between_two_parts() {
    let text = "[a](/docs/css%2FColor)\n[b](/docs/css/a%2Fb)\n[c](/web/css%2Fcolor/index.md)\n";
    let docs = [COLOR, ("web/css/a/b/index.md", "")];
    let root = collection("addresses-15-slash", CSS, text, &docs);
    let (code, lines) = report(&root);
    assert_eq!(code, 1);
    assert_eq!(
        lines,
        [
            "stops   guide.md:11: /docs/css%2FColor not found (looked for \
             web/css%2FColor/index.md). Correct the address, or remove the link.",
            "stops   guide.md:12: /docs/css/a%2Fb not found (looked for \
             web/css/a%2fb/index.md, setting /docs/css). Correct the address, or remove the link.",
            "stops   guide.md:13: /web/css%2Fcolor/index.md not found. Correct the address, or \
             remove the link.",
        ]
    );

    // No entry fits any more, but the link does not vanish from the report.
    let root = collection("addresses-15-slash-only", ONLY_CSS, text, &[COLOR]);
    let (_, lines) = report(&root);
    let first = lines.iter().find(|line| line.contains("guide.md:11: "));
    assert!(
        first.is_some_and(|line| line.contains("1 link begins with /docs/ and was not checked")),
        "{lines:?}"
    );
}

#[test]
fn check_18_a_full_web_address() {
    let text = "[a](https://docs.example.org/css/Color) <https://docs.example.org/css/Color>\n\
                [b](https://docs.example.org/css/Colour)\n\
                [c](https://example.org/css/Colour) [d](https://docs.example.org/html/A)\n";
    let root = collection("addresses-18", CSS, text, &[COLOR]);
    let (code, lines) = report(&root);
    assert_eq!(code, 1);
    assert_eq!(
        lines,
        [
            "stops   guide.md:12: https://docs.example.org/css/Colour not found (looked for \
          web/css/colour/index.md). Correct the address, or remove the link."
        ]
    );

    let root = collection("addresses-18-not-set", "", text, &[COLOR]);
    assert_eq!(report(&root), NOTHING);
}

#[test]
fn check_19_addresses_that_nothing_maps_are_counted() {
    let text = "[a](/en/setup)\n".repeat(299) + "[b](/en/dial.png#top) [c](/about) [d](/de/)\n";
    let root = collection("addresses-19", "", &text, &[]);
    let expected = vec![
        "listed  guide.md:11: 300 links begin with /en/ and were not checked. Map them in \
         lore.yaml: addresses."
            .to_string(),
        "listed  guide.md:310: 1 link begins with /about/ and was not checked. Map it in \
         lore.yaml: addresses."
            .to_string(),
        "listed  guide.md:310: 1 link begins with /de/ and was not checked. Map it in lore.yaml: \
         addresses."
            .to_string(),
    ];
    assert_eq!(report(&root), (0, expected));
}

#[test]
fn check_19_a_setting_for_another_site_does_not_hide_the_line() {
    let root = collection("addresses-19-other", CSS, "[a](/en/setup)\n", &[COLOR]);
    let (code, lines) = report(&root);
    assert_eq!((code, lines.len()), (0, 1), "{lines:?}");
}

#[test]
fn check_20_an_address_that_names_a_file_stops() {
    let root = collection(
        "addresses-20",
        "",
        "[a](/decisions/gone.md)\n[b](/en/help.md)\n[c](/decisions/gone)\n[d](/dial.png)\n\
         [e](/Decisions/a.md) [f](/decisions/a.md) [g](/decisions/)\n[h](/Decisions/gone)\n",
        &[("decisions/a.md", "")],
    );
    let labels = "about: /en/help\nsource: synthetic\n";
    let label = doc("").replacen("source: synthetic\n", labels, 1);
    write(&root, "label.md", label);
    let (code, lines) = report(&root);
    assert_eq!(code, 1);
    let stops: Vec<&str> = lines
        .iter()
        .filter(|line| line.starts_with("stops") && line.contains(" not found"))
        .map(|line| line.split(" not found").next().unwrap_or_default())
        .collect();
    assert_eq!(
        stops,
        [
            "stops   guide.md:11: /decisions/gone.md",
            "stops   guide.md:12: /en/help.md",
            "stops   guide.md:13: /decisions/gone",
            "stops   guide.md:14: /dial.png",
            "stops   guide.md:15: /Decisions/a.md",
            "stops   guide.md:16: /Decisions/gone",
            "stops   label.md:7: about /en/help",
        ]
    );
}

#[test]
fn check_25_a_site_that_writes_a_line_for_a_space() {
    let text = "## Try it\n\n## Try it\n\n[a](#try_it) [b](#try_it_2) [[guide#try_it]]\n\
                [c](#try-it)\n[d](#try_it_3)\n";
    let root = collection("addresses-25", "heading_space: _\n", text, &[]);
    let (code, lines) = report(&root);
    assert_eq!((code, lines.len()), (1, 2), "{lines:?}");
    assert!(lines[0].contains("guide.md:16: #try-it "), "{lines:?}");
    assert!(lines[1].contains("guide.md:17: #try_it_3 "), "{lines:?}");
}

/// Without keeping them, 6,000 links make the names of 6,000 headings 36 million
/// times, which takes far more than the limit.
#[test]
fn check_25_the_names_of_the_headings_are_made_once_for_each_page() {
    let headings: String = (0..6000).map(|n| format!("## Part {n}\n\n")).collect();
    let links: String = (0..6000)
        .map(|n| format!("[a](many.md#part_{n})\n"))
        .collect();
    let settings = "heading_space: _\n";
    let root = collection(
        "addresses-25-many",
        settings,
        &links,
        &[("many.md", &headings)],
    );
    let start = std::time::Instant::now();
    assert_eq!(report(&root), NOTHING);
    let took = start.elapsed();
    assert!(took < std::time::Duration::from_secs(8), "{took:?}");
}

#[test]
fn check_49_the_rule_of_the_site_that_the_link_leads_to() {
    let settings = "addresses:
  - {begins: /docs, folder: web, index: index.md, heading_space: '-'}
  - {begins: /wiki, folder: wiki, lower_case: true, heading_space: _}
";
    let page =
        "## Try it\n\n[a](/wiki/Setup#try_it) [b](#try-it) [c](../../wiki/setup.md#try_it)\n\
                [d](/wiki/Setup#try-it)\n";
    let root = collection(
        "addresses-49",
        settings,
        "",
        &[
            ("web/color/index.md", page),
            ("wiki/setup.md", "## Try it\n\n[a](/docs/color#try-it)\n"),
        ],
    );
    let (code, lines) = report(&root);
    assert_eq!(code, 1);
    assert_eq!(
        lines,
        ["stops   web/color/index.md:14: /wiki/Setup#try-it leads to no heading or name of this \
          form in wiki/setup.md (rule of /wiki: _ for a space). Write the heading as it is."]
    );
}

#[test]
fn check_45_a_deleted_file_that_an_address_leads_to() {
    let root = collection(
        "addresses-45",
        CSS,
        "[a](/docs/css/Color)\n[b](/docs/css/Hue)\n",
        &[("other.md", "[b](/docs/css/Colour)\n")],
    );
    // A symbolic link that is still there leads to the deleted file too.
    #[cfg(unix)]
    {
        write(&root, "web/css/hue/note.txt", "note");
        let link = root.join("web/css/hue/index.md");
        std::os::unix::fs::symlink("../color/index.md", link).unwrap();
    }
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_lore"))
        .args(["check", "--as-of", AS_OF, "--changed"])
        .arg("web/css/color/index.md")
        .current_dir(&root)
        .output()
        .expect("lore runs");
    let text = String::from_utf8(out.stdout).expect("UTF-8");
    assert_eq!(out.status.code(), Some(1));
    assert!(text.contains("guide.md:11: /docs/css/Color "), "{text}");
    #[cfg(unix)]
    assert!(text.contains("guide.md:12: /docs/css/Hue "), "{text}");
    // `other.md` has a broken link of its own, which led nowhere before.
    assert!(!text.contains("other.md"), "{text}");
}

#[test]
fn the_switch_for_the_network_stays_refused() {
    let root = collection("addresses-web", "", "", &[]);
    let out = lore([
        std::ffi::OsStr::new("check"),
        root.as_os_str(),
        "--web".as_ref(),
    ]);
    assert_eq!(out.code, 2);
    write(&root, "lore.yaml", format!("{CONFIG}web: true\n"));
    assert_eq!(check(&root, &[]).code, 2);
}
