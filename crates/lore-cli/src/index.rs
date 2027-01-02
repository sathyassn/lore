//! `lore index`: the Markdown index and its manifest.

use std::collections::HashSet;
use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use lore_core::config::IndexPlace;
use lore_core::folder::{cause, format_limit, read_bounded, Folder, MAX_CONTROL_BYTES};
use lore_core::index::{
    build as build_index, check_drift, existing_of, number_of, read_existing, show_target,
    tree_relative_path, DriftReport, Existing, Place,
};
use lore_core::privacy::{first_private_line, show_native_path};
use lore_core::unfinished::UNFINISHED;
use lore_core::{ArtifactKind, Config, Date, Index, IndexOutcome, Paths};
use lore_edit::outputs::{is_same_file, write_outputs, FileId, Outputs, ONE_FILE};

use crate::args::{answer, is_symlink_path, kind_of, take_value, Args, ParseError, Parsed};
use crate::check::open_shown;
use crate::command::{Command, Outcome};
use crate::privacy::{asked_paths, unknown_option};

pub const COMMAND: Option<Command> = Some(Command {
    name: "index",
    usage: || INDEX_USAGE.to_string(),
    run: |args| answer(parse_index_args(Args::new(args)), run_index),
});

const INDEX_USAGE: &str = "\
usage: lore index [PATH] [--as-of YYYY-MM-DD] [--format markdown|json] [--config FILE] [--output PATH] [--manifest FILE] [--check] [--hide-paths]

Makes the list of the documents in the collection that PATH (default: the
current folder) lies in, the nearest folder upwards that holds lore.yaml, and
writes it to index.md at the top of that folder. A note and its files stand in
one row; what has no labels yet stands under \"Not labelled yet\".

  --as-of YYYY-MM-DD     the day that stands in the first line and that review dates are compared
                         with (default: today, UTC)
  --format markdown|json without --output and --manifest: print the index, or the lore-manifest/v2
                         JSON manifest, and write nothing; with a folder as --output: write only this one
  --config FILE          use these settings, and take PATH itself as the collection
  --output PATH          write to this .md or .json file, or index.md and manifest.json to this folder
  --manifest FILE        write the lore-manifest/v2 JSON manifest to FILE
  --check                write nothing, and say whether the files fit the documents
  --hide-paths           print path#<sha256-12> instead of file names in messages
  --reveal-paths         accepted without effect; file names are shown by default

Lore replaces a file only if it is empty or if lore index made it and nobody has
changed it since. If nothing but the day in the first line differs, the file
stays as it is.

Faults in the documents do not stop the index. It says how many lore check
finds, without private data and without a last_reviewed that lies in the future,
because that depends on the day. What could not be read stands under \"Could not
be read\". While a run of another command is not finished, no index is made.

exit status: 0 everything was read; 1 --check found an index that is out of date; 2 something could not be read, a run is not finished, wrong call or settings, or an output error";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IndexFormat {
    Markdown,
    Json,
}

struct IndexArgs {
    root: PathBuf,
    as_of: Option<Date>,
    format: Option<IndexFormat>,
    config: Option<PathBuf>,
    output: Option<PathBuf>,
    manifest: Option<PathBuf>,
    check: bool,
    paths: Paths,
}

impl ParseError {
    fn index(message: impl Into<String>) -> Self {
        ParseError::with_usage(message, INDEX_USAGE)
    }
}

fn parse_index_args(mut iter: Args) -> Result<Parsed<IndexArgs>, ParseError> {
    let mut root: Option<PathBuf> = None;
    let mut as_of = None;
    let mut format = None;
    let mut config = None;
    let mut output = None;
    let mut manifest = None;
    let mut check_mode = false;
    // Each option below that takes a value.
    let with_value = ["--as-of", "--format", "--config", "--output", "--manifest"];
    let paths = asked_paths(iter.clone(), &with_value);
    let show = |value: &OsStr| show_native_path(paths, Path::new(value));
    while let Some(arg) = iter.next() {
        let (flag, inline) = iter.split_flag(arg);
        match flag {
            Some("-h" | "--help") => return Ok(Parsed::Help(INDEX_USAGE.to_string())),
            Some("--as-of") => {
                let raw = take_value("--as-of", inline, &mut iter).map_err(ParseError::index)?;
                as_of = Some(raw.to_str().and_then(Date::parse_iso).ok_or_else(|| {
                    let text = show(&raw);
                    ParseError::index(format!("--as-of `{text}` is not a YYYY-MM-DD date"))
                })?);
            }
            Some("--format") => {
                let raw = take_value("--format", inline, &mut iter).map_err(ParseError::index)?;
                format = Some(match raw.to_str() {
                    Some("markdown") => IndexFormat::Markdown,
                    Some("json") => IndexFormat::Json,
                    _ => {
                        return Err(ParseError::index(format!(
                            "--format `{}` is not markdown or json",
                            show(&raw)
                        )));
                    }
                });
            }
            Some("--config") => {
                let raw = take_value("--config", inline, &mut iter).map_err(ParseError::index)?;
                config = Some(PathBuf::from(raw));
            }
            Some("--output") => {
                let raw = take_value("--output", inline, &mut iter).map_err(ParseError::index)?;
                if raw.is_empty() {
                    return Err(ParseError::index("--output cannot be empty"));
                }
                output = Some(PathBuf::from(raw));
            }
            Some("--manifest") => {
                let raw = take_value("--manifest", inline, &mut iter).map_err(ParseError::index)?;
                if raw.is_empty() {
                    return Err(ParseError::index("--manifest cannot be empty"));
                }
                manifest = Some(PathBuf::from(raw));
            }
            Some("--check") if inline.is_none() => check_mode = true,
            Some("--hide-paths") if inline.is_none() => {}
            // Names are shown anyway; earlier versions needed this for it.
            Some("--reveal-paths") if inline.is_none() => {}
            _ if iter.is_option(arg) => {
                return Err(ParseError::index(unknown_option(paths, arg)));
            }
            _ => {
                if root.is_some() {
                    return Err(ParseError::index(format!(
                        "unexpected argument `{}`",
                        show(arg)
                    )));
                }
                root = Some(PathBuf::from(arg));
            }
        }
    }
    Ok(Parsed::Run(IndexArgs {
        root: root.unwrap_or_else(|| PathBuf::from(".")),
        as_of,
        format,
        config,
        output,
        manifest,
        check: check_mode,
        paths,
    }))
}

/// The name of the index at the top of a collection.
const INDEX_FILE: &str = "index.md";

enum TargetMode {
    Stdout(IndexFormat),
    /// [`INDEX_FILE`] at the top of the collection.
    Usual,
    Files(Vec<Target>),
}

/// A file to write or to compare.
struct Target {
    kind: ArtifactKind,
    path: PathBuf,
    /// What messages call it.
    name: String,
}

impl Target {
    fn given(kind: ArtifactKind, path: PathBuf, paths: Paths) -> Target {
        Target {
            kind,
            name: show_target(paths, &path),
            path,
        }
    }
}

fn has_ext_ascii(path: &Path, exts: &[&str]) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| exts.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

fn ends_with_separator(path: &Path) -> bool {
    let bytes = path.as_os_str().as_encoded_bytes();
    bytes.ends_with(b"/") || (cfg!(windows) && bytes.ends_with(b"\\"))
}

/// Whether a named pipe, a device or a socket is at `path`.
fn is_special_file(path: &Path) -> bool {
    kind_of(path).is_some_and(|kind| !kind.is_file() && !kind.is_dir() && !kind.is_symlink())
}

fn not_a_regular_file(output: &str) -> String {
    format!(
        "output {output} is not a regular file. Nothing written. Give another path with --output \
         or --manifest."
    )
}

fn is_a_link(output: &str) -> String {
    format!(
        "refusing symbolic link output {output}. Nothing written. Remove the link, or give \
         another path with --output or --manifest."
    )
}

fn resolve_targets(args: &IndexArgs) -> Result<TargetMode, String> {
    if args.output.is_none() && args.manifest.is_none() {
        return match args.format {
            Some(_) if args.check => Err(
                "--check with --format needs --output or --manifest. Pass --output PATH or \
                 --manifest FILE, or leave out --format."
                    .to_string(),
            ),
            Some(format) => Ok(TargetMode::Stdout(format)),
            None => Ok(TargetMode::Usual),
        };
    }

    let shown = |path: &Path| show_target(args.paths, path);
    for given in [&args.output, &args.manifest].into_iter().flatten() {
        // A pipe without a known ending would pass for a folder to create.
        if is_special_file(given) {
            return Err(not_a_regular_file(&shown(given)));
        }
    }

    let mut md_target: Option<PathBuf> = None;
    let mut manifest_target: Option<PathBuf> = None;

    if let Some(out_path) = &args.output {
        if is_symlink_path(out_path) {
            return Err(is_a_link(&shown(out_path)));
        }
        let is_dir = out_path.is_dir() || ends_with_separator(out_path);
        if !is_dir && has_ext_ascii(out_path, &["md", "markdown"]) {
            if args.format == Some(IndexFormat::Json) {
                return Err(
                    "--format json conflicts with Markdown --output file. Use --format markdown, \
                     or give a .json path with --output."
                        .to_string(),
                );
            }
            md_target = Some(out_path.clone());
        } else if !is_dir && has_ext_ascii(out_path, &["json"]) {
            if args.format == Some(IndexFormat::Markdown) {
                return Err(
                    "--format markdown conflicts with JSON --output file. Use --format json, or \
                     give a .md path with --output."
                        .to_string(),
                );
            }
            if args.manifest.is_some() {
                return Err(
                    "--manifest cannot be combined with a JSON --output file. Use a Markdown or \
                     folder --output, or leave out --manifest."
                        .to_string(),
                );
            }
            manifest_target = Some(out_path.clone());
        } else if !is_dir && out_path.is_file() {
            match args.format {
                Some(IndexFormat::Markdown) => md_target = Some(out_path.clone()),
                Some(IndexFormat::Json) => {
                    if args.manifest.is_some() {
                        return Err(
                            "--manifest cannot be combined with a JSON --output file. Use a \
                             Markdown or folder --output, or leave out --manifest."
                                .to_string(),
                        );
                    }
                    manifest_target = Some(out_path.clone());
                }
                None => {
                    return Err(format!(
                        "--output {} exists and is not a directory. Give a .md or .json file \
                         with --format, or another folder with --output.",
                        shown(out_path)
                    ));
                }
            }
        } else {
            match args.format {
                Some(IndexFormat::Markdown) => md_target = Some(out_path.join(INDEX_FILE)),
                Some(IndexFormat::Json) => manifest_target = Some(out_path.join("manifest.json")),
                None => {
                    md_target = Some(out_path.join(INDEX_FILE));
                    manifest_target = Some(out_path.join("manifest.json"));
                }
            }
        }
    }

    if let Some(m_path) = &args.manifest {
        if is_symlink_path(m_path) {
            return Err(is_a_link(&shown(m_path)));
        }
        manifest_target = Some(m_path.clone());
    }

    if let (Some(md), Some(mf)) = (&md_target, &manifest_target) {
        if is_same_file(md, mf) {
            return Err(one_file(&[shown(md), shown(mf)]));
        }
    }

    let mut targets = Vec::new();
    for (kind, path) in [
        (ArtifactKind::Markdown, md_target),
        (ArtifactKind::Manifest, manifest_target),
    ] {
        targets.extend(path.map(|path| Target::given(kind, path, args.paths)));
    }
    for target in &targets {
        if is_symlink_path(&target.path) {
            return Err(is_a_link(&target.name));
        }
        refuse_blocked(target, args.paths)?;
    }
    Ok(TargetMode::Files(targets))
}

/// `message` with the name of each output in place of its path.
fn named(targets: &[Target], paths: Paths, message: String) -> String {
    let mut message = message;
    for target in targets {
        match paths {
            Paths::Revealed => {
                let masked = lore_core::privacy::show_native_path(Paths::Revealed, &target.path);
                if masked != target.name {
                    message = message.replace(&masked, &target.name);
                }
                let raw = target.path.display().to_string();
                if raw != target.name {
                    message = message.replace(&raw, &target.name);
                }
            }
            Paths::Redacted => {
                let written = show_target(Paths::Redacted, &target.path);
                if written != target.name {
                    message = message.replace(&written, &target.name);
                }
            }
        }
    }
    message
}

/// `message` with `target`'s masked or raw `Display` path replaced by its shown
/// or redacted `target.name` (used for single-target core errors such as
/// `check_drift`).
fn named_raw(target: &Target, mut message: String) -> String {
    let masked = lore_core::privacy::show_native_path(Paths::Revealed, &target.path);
    if masked != target.name {
        message = message.replace(&masked, &target.name);
    }
    let raw = target.path.display().to_string();
    if raw != target.name {
        message = message.replace(&raw, &target.name);
    }
    message
}

fn one_file(names: &[String]) -> String {
    format!(
        "{} would be the same file. Nothing written. Give two different paths with --output and \
         --manifest.",
        names.join(" and ")
    )
}

/// Refuses an output below something that is not a folder: no folder can be
/// made there. Nobody should wait for the documents to be read to learn it.
fn refuse_blocked(target: &Target, paths: Paths) -> Result<(), String> {
    for above in target.path.ancestors().skip(1) {
        let Ok(meta) = fs::metadata(above) else {
            continue;
        };
        if meta.is_dir() {
            break;
        }
        return Err(format!(
            "{}: {} is {}. Nothing written. Give another path with --output or --manifest.",
            target.name,
            show_target(paths, above),
            if meta.is_file() {
                "a file"
            } else {
                "not a folder"
            }
        ));
    }
    Ok(())
}

/// Looks at the place of an output. A symbolic link, a folder or another
/// special file there is an error.
fn look_at(target: &Target) -> Result<Existing, String> {
    match kind_of(&target.path) {
        Some(kind) if kind.is_symlink() => return Err(is_a_link(&target.name)),
        Some(kind) if !kind.is_file() => return Err(not_a_regular_file(&target.name)),
        _ => {}
    }
    read_existing(&target.path)
        .map_err(|e| format!("cannot read output {}: {}", target.name, cause(e.kind())))
}

/// The content of the output that `target` replaces, if there is one. Refuses
/// to write over a file that `lore index` did not make, wherever it lies.
fn own_content(target: &Target, existing: Existing) -> Result<Option<Vec<u8>>, String> {
    let option = match target.kind {
        ArtifactKind::Markdown => "--output",
        ArtifactKind::Manifest => "--output or --manifest",
    };
    let name = &target.name;
    match existing {
        Existing::Nothing => Ok(None),
        Existing::Own(content) => Ok(Some(content)),
        Existing::Foreign { by_hand: true } => Err(format!(
            "{name} was changed by hand. Not overwritten. Remove it or give another name with \
             {option}."
        )),
        Existing::Foreign { by_hand: false } => Err(format!(
            "{name} was not made by Lore. Nothing written. Give another place with {option}."
        )),
        Existing::TooLarge { limit } => Err(format!(
            "cannot read output {name}: larger than {}. Nothing written.",
            format_limit(limit)
        )),
    }
}

fn run_index(args: IndexArgs) -> Result<Outcome, String> {
    let writes_files =
        !args.check && (args.output.is_some() || args.manifest.is_some() || args.format.is_none());
    if writes_files {
        lore_edit::write::check_write_support(
            lore_edit::write::Platform::current(),
            lore_edit::write::WriteKind::IndexOutput,
        )
        .map_err(|stopped| stopped.message())?;
    }
    let mode = resolve_targets(&args)?;
    let (root, config) = open_shown(&args.root, args.config.as_deref(), args.paths)?;
    let as_of = args.as_of.unwrap_or_else(Date::today_utc);

    let canonical_root = fs::canonicalize(&root).map_err(|e| {
        format!(
            "cannot open tree {}: {}",
            show_target(args.paths, &root),
            cause(e.kind())
        )
    })?;
    if !canonical_root.is_dir() {
        return Err(format!(
            "{} is not a directory. Pass a folder path to lore index.",
            show_target(args.paths, &canonical_root)
        ));
    }
    let (targets, printed) = match mode {
        TargetMode::Stdout(format) => (Vec::new(), Some(format)),
        TargetMode::Files(targets) => (targets, None),
        TargetMode::Usual => {
            let usual = Target {
                kind: ArtifactKind::Markdown,
                path: canonical_root.join(INDEX_FILE),
                name: show_target(args.paths, Path::new(INDEX_FILE)),
            };
            (vec![usual], None)
        }
    };

    let mut place = Place::default();
    for target in &targets {
        if let (ArtifactKind::Markdown, Some(folder)) = (target.kind, target.path.parent()) {
            place = Place::of(&canonical_root, folder).ok_or_else(|| {
                format!(
                    "{} and the collection share no folder, so its links would need the full path \
                     of the collection. Nothing written. Give another place with --output.",
                    target.name
                )
            })?;
        }
    }

    // The folders of the outputs are held from the first look on: it goes
    // through them, and so does the writing. Below the collection, and below
    // the folder where the command runs, no link is followed; they may lie
    // behind one themselves. A check refuses the same links as a write, and
    // reads no further.
    let mut opened = None;
    let mut found = Vec::new();
    if !targets.is_empty() {
        let paths: Vec<&Path> = targets.iter().map(|target| target.path.as_path()).collect();
        let here = std::env::current_dir().unwrap_or_default();
        let projects = [root.as_path(), canonical_root.as_path(), here.as_path()];
        let outputs = Outputs::open(&projects, &paths, args.paths)
            .map_err(|e| named(&targets, args.paths, e))?;
        if !args.check {
            found = outputs.look().map_err(|e| named(&targets, args.paths, e))?;
            opened = Some(outputs);
        }
    }
    let mut existed = Vec::new();
    let mut olds = Vec::new();
    let mut tree_outputs = HashSet::new();
    for (n, target) in targets.iter().enumerate() {
        if args.check {
            // A document named as an output is still a document.
            match look_at(target)? {
                Existing::Foreign { .. } => continue,
                Existing::TooLarge { limit } => {
                    return Err(format!(
                        "cannot read output {}: larger than {}. Nothing written.",
                        target.name,
                        format_limit(limit)
                    ));
                }
                Existing::Nothing | Existing::Own(_) => {}
            }
        } else {
            let (id, old) = match found[n].take() {
                Some((id, content)) => (Some(id), own_content(target, existing_of(content))?),
                None => (None, None),
            };
            existed.push(old.as_ref().and(id));
            olds.push(old);
        }
        if let Some(rel) = tree_relative_path(&canonical_root, &target.path) {
            tree_outputs.insert(rel);
        }
    }

    let IndexOutcome { index, report } =
        build_index(&canonical_root, &config, as_of, &tree_outputs).map_err(|e| {
            let said = e.to_string();
            match args.paths {
                Paths::Revealed => said,
                Paths::Redacted => {
                    let redacted = show_target(args.paths, &canonical_root);
                    let masked =
                        lore_core::privacy::show_native_path(Paths::Revealed, &canonical_root);
                    said.replace(&masked, &redacted)
                        .replace(&canonical_root.display().to_string(), &redacted)
                }
            }
        })?;

    // A document may lie there twice until that run is finished.
    if let Some(run) = report.unfinished_run() {
        let run = run.sentence(args.paths);
        return Ok(Outcome {
            stdout: String::new(),
            stderr: format!(
                "lore: {UNFINISHED}: {run}\nNo index is made until that run is finished.\n"
            ),
            code: 2,
        });
    }

    let rendered: Vec<String> = targets
        .iter()
        .map(|target| match target.kind {
            ArtifactKind::Markdown => index.to_markdown_at(&place),
            ArtifactKind::Manifest => index.to_manifest_json(),
        })
        .collect();
    for (target, body) in targets.iter().zip(&rendered) {
        refuse_private(&target.name, body, &config)?;
    }

    // Faults in what was read are for `lore check` to judge.
    let mut code = 0;
    let mut stderr = String::new();
    if let Some(omissions) = index.omissions(args.paths, &report.privacy_off) {
        code = 2;
        if printed.is_none() && !args.check {
            stderr.push_str("Index written with omissions. ");
        }
        stderr.push_str(&omissions);
        stderr.push('\n');
    }
    if !report.is_clean() {
        stderr.push_str(
            "lore check says the following. Private data is not searched for here, and a \
             last_reviewed in the future is not counted in the index.\n",
        );
        stderr.push_str(&report.to_text(args.paths));
    }

    let stdout = match printed {
        Some(IndexFormat::Markdown) => {
            let body = index.to_markdown();
            refuse_private("the index", &body, &config)?;
            body
        }
        Some(IndexFormat::Json) => {
            let body = index.to_manifest_json();
            refuse_private("the index", &body, &config)?;
            body
        }
        None if args.check => {
            let mut items = Vec::with_capacity(targets.len());
            for (target, text) in targets.iter().zip(rendered) {
                let one = check_drift(&[(target.kind, target.path.clone(), text)])
                    .map_err(|e| named_raw(target, e.to_string()))?;
                items.extend(one.items);
            }
            let drift = DriftReport { items };
            if !drift.is_up_to_date() {
                code = code.max(1);
            }
            let names: Vec<&str> = targets.iter().map(|target| target.name.as_str()).collect();
            format!("{}{}\n", drift.to_text(&names), index.faults_line())
        }
        None => {
            let outputs = opened.ok_or("the output folders were not opened")?;
            let mut said = write(
                &targets, outputs, rendered, existed, olds, &index, args.paths,
            )?;
            said.text.push_str(&format!("{}\n", index.faults_line()));
            let usual = canonical_root.join(INDEX_FILE);
            let is_usual = targets.iter().any(|t| is_same_file(&t.path, &usual));
            if is_usual && said.is_new {
                said.text.push_str(&not_committed(&canonical_root, &config));
            }
            said.text
        }
    };
    Ok(Outcome {
        stdout,
        stderr,
        code,
    })
}

struct Said {
    text: String,
    /// Whether anything was written.
    is_new: bool,
}

/// Writes each of the `targets` that would say something new.
fn write(
    targets: &[Target],
    opened: Outputs,
    rendered: Vec<String>,
    existed: Vec<Option<FileId>>,
    olds: Vec<Option<Vec<u8>>>,
    index: &Index,
    paths: Paths,
) -> Result<Said, String> {
    let compared: Vec<_> = targets
        .iter()
        .zip(&rendered)
        .map(|(target, text)| (target.kind, text.as_str()))
        .collect();
    let changes = opened
        .changed(&compared, &existed, &olds)
        .map_err(|message| named(targets, paths, message))?;
    let mut names = Vec::new();
    let mut outputs = Vec::new();
    let mut ids = Vec::new();
    for (((target, text), id), changed) in targets.iter().zip(rendered).zip(existed).zip(&changes) {
        if !changed {
            continue;
        }
        names.push(target.name.clone());
        outputs.push((target.kind, target.path.clone(), text));
        ids.push(id);
    }
    let mut counts = number_of(index.documents.len(), "document");
    if index.files > 0 {
        counts = format!("{counts}, {}", number_of(index.files, "file"));
    }
    if outputs.is_empty() {
        let names: Vec<&str> = targets.iter().map(|target| target.name.as_str()).collect();
        let are = if names.len() == 1 { "is" } else { "are" };
        return Ok(Said {
            text: format!(
                "{} {are} up to date ({counts}). Nothing written.\n",
                names.join(" and ")
            ),
            is_new: false,
        });
    }
    let target_at = |path: &Path| targets.iter().find(|target| target.path == path);
    // Right before an output is replaced, the bytes it holds then, as they
    // were read through its open folder.
    let may_replace = |_, path: &Path, content: &[u8]| match target_at(path) {
        Some(target) => own_content(target, existing_of(content.to_vec())).map(drop),
        None => Err(format!("{} is no output", show_target(paths, path))),
    };
    let opened = opened.only(&changes);
    write_outputs(opened, &outputs, &ids, &may_replace).map_err(|message| {
        if message == ONE_FILE {
            return one_file(&names);
        }
        named(targets, paths, message)
    })?;
    Ok(Said {
        text: match names.as_slice() {
            [name] => format!("{name} written ({counts}).\n"),
            names => format!("wrote {} ({counts})\n", names.join(" and ")),
        },
        is_new: true,
    })
}

/// Stops before anything is written if a private value from a document would
/// go into an output. The message names the line, never the value.
fn refuse_private(shown: &str, body: &str, config: &Config) -> Result<(), String> {
    let plain = unescaped(body);
    let found = [body, plain.as_str()]
        .into_iter()
        .filter_map(|text| first_private_line(text, config))
        .min_by_key(|(line, _)| *line);
    match found {
        Some((line, kind)) => Err(format!(
            "{shown}:{line}: private data ({}) from a document would be written there. \
             Nothing written. Take it out of the document, or allow it in lore.yaml.",
            kind.as_str()
        )),
        None => Ok(()),
    }
}

/// The text without the backslashes of Markdown and JSON escapes, line for
/// line, so that an escaped value is found too.
fn unescaped(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match chars.peek() {
            Some(&next) if c == '\\' && next.is_ascii_punctuation() => {
                out.push(next);
                chars.next();
            }
            _ => out.push(c),
        }
    }
    out
}

/// Says that the index at the top of a Git repository is not to be committed,
/// unless the settings want it there. Two branches would change it in the same
/// lines.
fn not_committed(root: &Path, config: &Config) -> String {
    let is_in_git = root
        .ancestors()
        .any(|folder| folder.join(".git").symlink_metadata().is_ok());
    if config.index == IndexPlace::Committed || !is_in_git {
        return String::new();
    }
    let file = Folder::open(root).and_then(|root| root.file(Path::new(".gitignore")));
    // Without it, or without readable text in it, nothing is ignored.
    let ignored = file
        .ok()
        .and_then(|file| read_bounded(&file, MAX_CONTROL_BYTES).ok())
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or_default();
    let is_ignored = ignored
        .lines()
        .any(|line| matches!(line.trim_end(), "/index.md" | "index.md"));
    if is_ignored {
        "index.md is not committed here (index: local).\n".to_string()
    } else {
        "index.md is not to be committed here (index: local). Write /index.md into .gitignore.\n"
            .to_string()
    }
}
