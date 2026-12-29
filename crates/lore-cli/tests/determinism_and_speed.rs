//! Determinism and the synthetic benchmark.
//!
//! The generator builds the same tree for the same seed: 2,000 documents in
//! 20 folders, each with headings, relative links (some with anchors),
//! wikilinks and external URLs, plus a fixed share of problems.

mod common;

use std::fmt::Write as _;
use std::path::Path;
use std::time::{Duration, Instant};

use common::{check, fixtures, scratch, write, CONFIG};

const SEED: u64 = 0x5EED_1E55_0000_0001;
const DOCS: usize = 2_000;
const AREAS: usize = 20;

/// xorshift64*: small, fixed and good enough for test data.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn doc_path(i: usize) -> String {
    format!("area-{:02}/doc-{i:04}.md", i % AREAS)
}

/// Writes the synthetic tree for `seed` under `root`.
pub fn generate(root: &Path, seed: u64) {
    let mut rng = Rng(seed);
    write(root, "lore.yaml", CONFIG);
    let mut readme = String::from("---\ntype: doc\ntitle: Bench\ndate: 2026-01-01\nowner: bench\nstatus: active\nsource: generator\nlast_reviewed: 2026-06-01\n---\n\n# Bench\n\n");
    for area in 0..AREAS {
        let _ = writeln!(readme, "- [area {area}](area-{area:02}/doc-{area:04}.md)");
    }
    write(root, "README.md", readme);
    for i in 0..DOCS {
        let day = 1 + rng.below(28);
        let month = 1 + rng.below(6);
        let mut text = format!(
            "---\ntype: doc\ntitle: Document {i}\ndate: 2026-01-01\nowner: team-{}\nstatus: active\nsource: generator\nlast_reviewed: 2026-{month:02}-{day:02}\n---\n\n# Document {i}\n\n",
            rng.below(7)
        );
        for section in 0..3 {
            let _ = writeln!(
                text,
                "## Section {section}\n\nSome prose about item {i} in section {section}.\n"
            );
        }
        // The next document always links here, so most documents have an
        // inbound link; random links add a graph on top.
        let next = (i + 1) % DOCS;
        let _ = writeln!(text, "Next: [doc {next}](../{}#section-1).", doc_path(next));
        for _ in 0..6 {
            let j = rng.below(DOCS);
            match rng.below(10) {
                0 => {
                    let _ = writeln!(text, "See [[doc-{j:04}]].");
                }
                1 => {
                    let _ = writeln!(text, "External: [site](https://example.com/{j}).");
                }
                2 if rng.below(20) == 0 => {
                    let _ = writeln!(
                        text,
                        "Broken: [gone](../{}/missing-{j}.md).",
                        doc_path(j).split('/').next().unwrap()
                    );
                }
                _ => {
                    let _ = writeln!(
                        text,
                        "Related: [doc {j}](../{}#section-{}).",
                        doc_path(j),
                        rng.below(3)
                    );
                }
            }
        }
        let _ = writeln!(text, "\n```\n[not a link](nowhere.md)\n```");
        write(root, &doc_path(i), text);
    }
}

#[test]
fn reports_are_byte_identical_across_runs() {
    let mut trees: Vec<std::path::PathBuf> =
        ["frontmatter", "provenance", "freshness", "links", "orphans"]
            .iter()
            .flat_map(|c| ["fail", "pass"].map(|v| fixtures().join("check").join(c).join(v)))
            .collect();
    trees.push(fixtures().join("journey/before"));
    let generated = scratch("determinism-generated");
    generate(&generated, SEED);
    trees.push(generated);

    for root in &trees {
        for extra in [
            &["--format", "json"][..],
            &["--format", "json", "--hide-paths"][..],
            &[][..],
        ] {
            let a = check(root, extra);
            let b = check(root, extra);
            assert!(
                a.code == 0 || a.code == 1,
                "{}: {}",
                root.display(),
                a.stderr
            );
            assert_eq!(a.code, b.code);
            assert!(
                a.stdout_bytes == b.stdout_bytes,
                "{} differs between runs",
                root.display()
            );
        }
        // Canonical form: parsing and re-printing with sorted keys gives the
        // same bytes.
        let out = check(root, &["--format", "json"]);
        let value: serde_json::Value = serde_json::from_str(&out.stdout).unwrap();
        let mut again = serde_json::to_string_pretty(&value).unwrap();
        again.push('\n');
        assert_eq!(
            again,
            out.stdout,
            "{} is not in canonical form",
            root.display()
        );
    }
}

#[test]
fn generator_is_deterministic_for_a_seed() {
    let a = scratch("generator-a");
    let b = scratch("generator-b");
    generate(&a, SEED);
    generate(&b, SEED);
    for i in [0, 1, 999, DOCS - 1] {
        let rel = doc_path(i);
        assert_eq!(
            std::fs::read(a.join(&rel)).unwrap(),
            std::fs::read(b.join(&rel)).unwrap(),
            "{rel}"
        );
    }
    let c = scratch("generator-c");
    generate(&c, SEED + 1);
    assert_ne!(
        std::fs::read(a.join(doc_path(5))).unwrap(),
        std::fs::read(c.join(doc_path(5))).unwrap()
    );
}

#[test]
fn warm_run_on_two_thousand_documents_is_under_two_seconds() {
    let root = scratch("bench");
    generate(&root, SEED);
    // Warm the file system cache.
    let warm = check(&root, &["--format", "json"]);
    assert_eq!(
        warm.code, 1,
        "the generated tree carries a few broken links: {}",
        warm.stderr
    );
    let report: serde_json::Value = serde_json::from_str(&warm.stdout).unwrap();
    assert_eq!(report["summary"]["documents"], DOCS + 1);

    let started = Instant::now();
    let timed = check(&root, &["--format", "json"]);
    let elapsed = started.elapsed();
    eprintln!("lore check on {} documents: {elapsed:?}", DOCS + 1);
    assert_eq!(timed.stdout_bytes, warm.stdout_bytes);
    assert!(
        elapsed < Duration::from_secs(2),
        "warm run took {elapsed:?}"
    );
}
