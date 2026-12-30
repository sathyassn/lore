//! Read-only privacy and secret scanner (`lore privacy`, `lore-privacy/v2`).
//!
//! Scans in-scope Markdown documents, their names and the names of their
//! folders for private network literals (Tailscale `*.ts.net`, CGNAT
//! `100.64.0.0/10`, RFC 1918 IPv4), local workstation home paths
//! (`/Users/<name>/`, `/home/<name>/`, `C:\Users\<name>\`), common
//! secret/token prefixes and PEM private key headers, and email addresses.
//!
//! `lore check` uses the same [`scan`], so the two commands never disagree.
//!
//! Matched sensitive values are always redacted in both text and JSON reports
//! so `lore privacy` never echoes raw secrets or personal data. Like the rest
//! of `lore-core`, this module never writes files, opens network connections
//! or spawns processes.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashSet};
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{json, Map, Value};

use crate::config::{Config, CONFIG_FILE, DEFAULT_MAX_FILE_BYTES};
use crate::documents::{Cause, Unread};
use crate::folder::{cause, read_bounded, NotOpened, ReadBounded};
use crate::glob::{Glob, GlobError};
use crate::index::is_symlink_path;
use crate::report::{one_line, redact_bytes, Paths, TreePath};
use crate::{walk, InputError};

/// The privacy report schema identifier.
pub const PRIVACY_SCHEMA: &str = "lore-privacy/v2";

/// What stands in the place of a private value.
pub(crate) const HIDDEN: &str = "[hidden]";

/// Why a document was not searched that something else took the place of.
pub(crate) const CHANGED: &str = "it changed during the search, not searched. Run again.";

/// Which privacy category produced a finding. Order here is report order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PrivacyCategory {
    /// Private network or Tailscale literal.
    Network,
    /// Local workstation home path.
    Path,
    /// Secret token or private key header.
    Secret,
    /// Email address.
    Email,
}

impl PrivacyCategory {
    pub const ALL: [PrivacyCategory; 4] = [
        PrivacyCategory::Network,
        PrivacyCategory::Path,
        PrivacyCategory::Secret,
        PrivacyCategory::Email,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            PrivacyCategory::Network => "network",
            PrivacyCategory::Path => "path",
            PrivacyCategory::Secret => "secret",
            PrivacyCategory::Email => "email",
        }
    }
}

/// Where a private value stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    Text,
    FileName,
    FolderName,
}

impl Place {
    fn as_str(self) -> &'static str {
        match self {
            Place::Text => "text",
            Place::FileName => "file-name",
            Place::FolderName => "folder-name",
        }
    }
}

/// Built-in non-account home path placeholder form shown in `lore privacy --help`.
/// Real account names under `/home/` or `/Users/` are never exempted.
pub const SAMPLE_HOME_PLACEHOLDERS: &[&str] = &["/home/<user>"];

/// GitHub noreply email domain. Only full placeholders or `[bot]` addresses at
/// this domain are exempted; real account addresses stay findings.
pub const GITHUB_NOREPLY_DOMAIN: &str = "users.noreply.github.com";

/// Built-in sample email domains that do not stop privacy checks.
/// Subdomains of `example.*` also count as sample domains.
pub const SAMPLE_EMAIL_DOMAINS: &[&str] = &[
    "example.com",
    "example.org",
    "example.net",
    "example.invalid",
];

/// Built-in documentation IP ranges (RFC 5737, RFC 3849) that do not stop
/// privacy checks.
pub const SAMPLE_DOC_IPS: &[&str] = &[
    "192.0.2.0/24",
    "198.51.100.0/24",
    "203.0.113.0/24",
    "2001:db8::/32",
];

/// Exact IANA/RFC private-range CIDR block definitions (RFC 1918 and RFC 6598)
/// that name a standard block rather than a host or narrower subnet.
pub const SAMPLE_SPEC_CIDRS: &[&str] = &[
    "10.0.0.0/8",
    "172.16.0.0/12",
    "192.168.0.0/16",
    "100.64.0.0/10",
];

/// One description of the common sample values that do not stop privacy
/// checks, built from the single lists above and shown by `lore privacy --help`.
pub fn sample_values_help() -> String {
    let homes = SAMPLE_HOME_PLACEHOLDERS.join(", ");
    let domains = SAMPLE_EMAIL_DOMAINS.join(", ");
    let ips = SAMPLE_DOC_IPS.join(", ");
    let spec_cidrs = SAMPLE_SPEC_CIDRS.join(", ");
    format!(
        "Common sample values that do not stop:\n  \
         home path placeholders: {homes} (non-account placeholders only)\n  \
         email domains: {domains} (and subdomains of example.*)\n  \
         GitHub noreply: full placeholders or [bot] addresses at {GITHUB_NOREPLY_DOMAIN}\n  \
         documentation IP ranges: {ips}\n  \
         RFC private-range block names: {spec_cidrs}"
    )
}

fn is_sample_email_domain(domain: &str) -> bool {
    SAMPLE_EMAIL_DOMAINS.iter().any(|sample| {
        if domain == *sample {
            return true;
        }
        sample.starts_with("example.")
            && domain.len() > sample.len()
            && domain.ends_with(sample)
            && domain.as_bytes()[domain.len() - sample.len() - 1] == b'.'
    })
}

/// Whether an address at `users.noreply.github.com` is a robot (`[bot]`
/// directly before `@` with a name before it) or a full shell-variable
/// placeholder (`$USER@users.noreply.github.com`). A `[bot]` further left
/// exempts nothing.
fn is_github_noreply_exempt(
    line: &str,
    last_end: usize,
    start: usize,
    at: usize,
    domain: &str,
) -> bool {
    if domain != GITHUB_NOREPLY_DOMAIN {
        return false;
    }
    let before_at = &line[last_end.min(at)..at];
    if before_at.len() > 5
        && before_at.as_bytes()[before_at.len() - 5..].eq_ignore_ascii_case(b"[bot]")
        && before_at[..before_at.len() - 5]
            .chars()
            .next_back()
            .is_some_and(is_email_local_char)
    {
        return true;
    }
    // Full shell-variable placeholder such as `$USER@users.noreply.github.com`
    // (bracketed forms like `<id>+<login>@...` end in `>`/`}`/`]` and are
    // already skipped by `email_start`).
    let bound = last_end.min(start);
    let Some(before_dollar) = line[bound..start].strip_suffix('$') else {
        return false;
    };
    if before_dollar
        .chars()
        .next_back()
        .is_some_and(is_email_local_char)
    {
        return false;
    }
    let var = &line[start..at];
    !var.is_empty() && var.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// One privacy finding in one file.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PrivacyFinding {
    /// The tree-relative path of the file.
    pub path: TreePath,
    /// 1-based line number; 1 for a value in a name.
    pub line: usize,
    /// 1-based character column when the finding comes from file content.
    pub column: Option<usize>,
    pub category: PrivacyCategory,
    /// The kind, by the word that `lore.yaml` uses for it.
    pub code: &'static str,
    /// Redacted snippet that never contains the raw secret or personal value.
    pub redacted: Option<String>,
    pub place: Place,
}

impl PrivacyFinding {
    /// What was found and where, without the value, and the next step.
    /// `settings` is what messages call the settings file, if there is one.
    pub fn sentence(&self, settings: Option<&str>) -> String {
        let kind = match self.place {
            Place::Text => self.category.as_str(),
            Place::FileName => "private data in the file name",
            Place::FolderName => "private data in the folder name",
        };
        let end = match self.category {
            PrivacyCategory::Secret => ", value hidden",
            _ => "",
        };
        let next = match self.place {
            Place::Text => "Remove",
            Place::FileName | Place::FolderName => "Rename",
        };
        let allow = match settings {
            Some(settings) => format!("allow it under privacy in {}", one_line(settings)),
            None => format!(
                "create {CONFIG_FILE} with at least one type in the searched folder and add the \
                 exception there under privacy"
            ),
        };
        format!("{kind} ({}){end}. {next} it, or {allow}.", self.code)
    }

    fn name(
        path: TreePath,
        category: PrivacyCategory,
        code: &'static str,
        place: Place,
    ) -> PrivacyFinding {
        PrivacyFinding {
            path,
            line: 1,
            column: None,
            category,
            code,
            redacted: None,
            place,
        }
    }

    pub fn content(
        path: TreePath,
        line: usize,
        column: usize,
        category: PrivacyCategory,
        code: &'static str,
        redacted: impl Into<String>,
    ) -> Self {
        PrivacyFinding {
            path,
            line,
            column: Some(column),
            category,
            code,
            redacted: Some(redacted.into()),
            place: Place::Text,
        }
    }
}

/// Allowlist rule for private/CGNAT IPv4 literals: either an IPv4 CIDR block
/// (for example `192.168.1.0/24`) or a glob/exact IP string (for example
/// `10.0.0.1` or `10.0.0.*`).
#[derive(Clone, Debug)]
pub enum IpAllowRule {
    Cidr { network: u32, mask: u32 },
    Pattern(Glob),
}

impl IpAllowRule {
    /// Parses a CIDR block (`a.b.c.d/prefix`) or a glob pattern.
    pub fn parse(raw: &str) -> Result<Self, GlobError> {
        let trimmed = raw.trim();
        let error = |what, reason| GlobError {
            what,
            pattern: trimmed.to_string(),
            reason,
        };
        if trimmed.is_empty() {
            return Err(error("IP allow rule", "it is empty"));
        }
        if let Some((ip_part, prefix_part)) = trimmed.split_once('/') {
            let octets =
                parse_ipv4_exact(ip_part).ok_or_else(|| error("IPv4 CIDR", "bad IPv4 address"))?;
            let prefix: u32 = prefix_part
                .parse()
                .ok()
                .filter(|&p| p <= 32)
                .ok_or_else(|| error("IPv4 CIDR", "prefix must be 0 to 32"))?;
            let ip_u32 = u32::from_be_bytes(octets);
            let mask = if prefix == 0 {
                0
            } else {
                u32::MAX << (32 - prefix)
            };
            return Ok(IpAllowRule::Cidr {
                network: ip_u32 & mask,
                mask,
            });
        }
        Glob::new(trimmed).map(IpAllowRule::Pattern)
    }

    /// True when `ip` matches this rule.
    pub fn matches(&self, ip: [u8; 4], ip_text: &str) -> bool {
        match self {
            IpAllowRule::Cidr { network, mask } => (u32::from_be_bytes(ip) & *mask) == *network,
            IpAllowRule::Pattern(glob) => glob.is_match(ip_text),
        }
    }
}

/// Extra runtime allowlists merged with any `privacy` block in `lore.yaml`.
#[derive(Clone, Debug, Default)]
pub struct PrivacyOptions {
    /// Lowercase globs matched against lowercase email addresses.
    pub allow_emails: Vec<Glob>,
    /// Rules matched against RFC 1918 and CGNAT IPv4 addresses.
    pub allow_private_ips: Vec<IpAllowRule>,
    /// Tree-relative path globs skipped by the privacy scanner.
    pub allow_paths: Vec<Glob>,
}

impl PrivacyOptions {
    /// Compiles a case-insensitive email allowlist glob (for example `*@example.com`).
    pub fn parse_email_pattern(raw: &str) -> Result<Glob, GlobError> {
        let trimmed = raw.trim();
        let error = |reason| GlobError {
            what: "email allow pattern",
            pattern: trimmed.to_string(),
            reason,
        };
        if trimmed.is_empty() {
            return Err(error("it is empty"));
        }
        if trimmed.contains('/') {
            return Err(error("`/` is not allowed"));
        }
        Glob::new(&trimmed.to_ascii_lowercase())
    }

    /// Compiles a private IP allowlist rule (CIDR or glob).
    pub fn parse_ip_rule(raw: &str) -> Result<IpAllowRule, GlobError> {
        IpAllowRule::parse(raw)
    }
}

/// The result of one `lore privacy` run.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PrivacyReport {
    /// Number of documents searched.
    pub documents: usize,
    /// Sorted by path, line, column, category, code and redacted snippet.
    pub findings: Vec<PrivacyFinding>,
    /// Documents and folders that could not be read, sorted by path.
    pub not_read: Vec<Unread>,
    /// Values that the settings allow.
    pub allowed: usize,
    /// Values that only the options of this call allow.
    pub allowed_by_options: usize,
    /// Files left out because they are not Markdown.
    pub not_markdown: usize,
    /// Symbolic links, which are not followed.
    pub links: usize,
    /// Documents left out by `allow_paths`.
    pub skipped: usize,
    /// Documents left out by `exclude`.
    pub excluded: usize,
    /// What messages call the settings file, if there is one.
    pub settings: Option<String>,
    /// The kinds that the settings switch off.
    pub off: Vec<String>,
}

impl PrivacyReport {
    /// Whether everything was read and nothing was found.
    pub fn is_clean(&self) -> bool {
        self.exit_code() == 0
    }

    /// 2 if something could not be read, 1 if something was found, or else 0.
    pub fn exit_code(&self) -> u8 {
        if self.not_read.is_empty() {
            u8::from(!self.findings.is_empty())
        } else {
            2
        }
    }

    fn show(&self, paths: Paths, path: &TreePath) -> String {
        show_names(paths, path, &self.off, true)
    }

    fn count(&self, category: PrivacyCategory) -> usize {
        self.findings
            .iter()
            .filter(|f| f.category == category)
            .count()
    }

    /// The canonical `lore-privacy/v2` JSON report: sorted keys, two-space
    /// indent, trailing newline. Raw secrets are never included.
    pub fn to_json(&self, paths: Paths) -> String {
        let findings: Vec<Value> = self
            .findings
            .iter()
            .map(|f| {
                let mut object = Map::new();
                object.insert("category".into(), json!(f.category.as_str()));
                object.insert("code".into(), json!(f.code));
                if let Some(column) = f.column {
                    object.insert("column".into(), json!(column));
                }
                object.insert("line".into(), json!(f.line));
                let message = f.sentence(self.settings.as_deref());
                object.insert("message".into(), json!(message));
                object.insert("path".into(), json!(self.show(paths, &f.path)));
                object.insert("place".into(), json!(f.place.as_str()));
                if let Some(redacted) = &f.redacted {
                    object.insert("redacted".into(), json!(redacted));
                }
                Value::Object(object)
            })
            .collect();

        let mut by_category = Map::new();
        for category in PrivacyCategory::ALL {
            by_category.insert(category.as_str().into(), json!(self.count(category)));
        }

        let not_read: Vec<Value> = self
            .not_read
            .iter()
            .map(|unread| {
                json!({
                    "path": self.show(paths, &unread.path),
                    "code": unread.cause.as_str(),
                    "message": unread.reason,
                })
            })
            .collect();
        let report = json!({
            "schema": PRIVACY_SCHEMA,
            "paths": match paths {
                Paths::Redacted => "hidden",
                Paths::Revealed => "shown",
            },
            "has_settings": self.settings.is_some(),
            "git_history_searched": false,
            "switched_off": self.off,
            "summary": {
                "documents": self.documents,
                "findings": self.findings.len(),
                "by_category": by_category,
                "allowed_by_settings": self.allowed,
                "allowed_by_options": self.allowed_by_options,
                "not_read": self.not_read.len(),
                "left_out": {
                    "not_markdown": self.not_markdown,
                    "symbolic_links": self.links,
                    "allow_paths": self.skipped,
                    "exclude": self.excluded,
                },
            },
            "findings": findings,
            "not_read": not_read,
        });
        let mut out =
            serde_json::to_string_pretty(&report).expect("a JSON value always serializes");
        out.push('\n');
        out
    }

    /// What was read and what was not, then a line for each thing that could
    /// not be read and for each finding. A found value is never shown, also
    /// not one in a name.
    pub fn to_text(&self, paths: Paths) -> String {
        let found = self.findings.len();
        let settings = one_line(self.settings.as_deref().unwrap_or(CONFIG_FILE));
        let mut out = format!(
            "{} document{} read{}, {found} finding{}. Not read: {}.\n",
            self.documents,
            plural(self.documents),
            if self.settings.is_some() {
                ""
            } else {
                " (no lore.yaml)"
            },
            plural(found),
            self.left_out(),
        );
        out.push_str(
            "Only the files as they are now were read. Older versions in Git were not searched.\n",
        );
        let allowed = [
            (self.allowed, &*settings),
            (self.allowed_by_options, "the options of this call"),
        ];
        let allowed: Vec<String> = allowed
            .iter()
            .filter(|(count, _)| *count > 0)
            .map(|(count, by)| format!("{count} allowed by {by}"))
            .collect();
        if !allowed.is_empty() {
            let _ = writeln!(out, "{found} found, {}", allowed.join(", "));
        }
        if !self.off.is_empty() {
            let _ = writeln!(
                out,
                "Not searched for, switched off in {settings}: {}",
                self.off.join(", ")
            );
        }
        for unread in &self.not_read {
            let path = one_line(&self.show(paths, &unread.path));
            let _ = match unread.cause {
                Cause::Folder => {
                    writeln!(out, "Scan incomplete. Could not read {path}/.")
                }
                _ => writeln!(out, "unread  {path}: {}", unread.reason),
            };
        }
        for f in &self.findings {
            let path = one_line(&self.show(paths, &f.path));
            let sentence = f.sentence(self.settings.as_deref());
            let _ = writeln!(out, "stops   {path}:{}: {sentence}", f.line);
        }
        out
    }

    /// The files that were left out on purpose, in words.
    fn left_out(&self) -> String {
        let files = |count: usize| match count {
            1 => "1 file that is not Markdown".to_string(),
            count => format!("{count} files that are not Markdown"),
        };
        let documents =
            |count: usize, by: &str| format!("{count} document{} left out by {by}", plural(count));
        let mut out = vec![files(self.not_markdown)];
        if self.links > 0 {
            out.push(format!(
                "{} symbolic link{}",
                self.links,
                plural(self.links)
            ));
        }
        if self.skipped > 0 {
            out.push(documents(self.skipped, "allow_paths"));
        }
        if self.excluded > 0 {
            out.push(documents(self.excluded, "exclude"));
        }
        out.join(", ")
    }
}

/// What the settings and the options of a call allow.
struct Rules<'a> {
    settings: Option<&'a Config>,
    options: &'a PrivacyOptions,
    findings: Vec<PrivacyFinding>,
    allowed: usize,
    allowed_by_options: usize,
    /// Whether an entry for one file counts. Not for a file that Lore
    /// writes from many documents.
    per_file: bool,
}

impl Rules<'_> {
    /// Whether `value`, of the kind `kind`, is a finding. If something allows
    /// it, it is counted instead.
    fn stops(&mut self, shown_path: &str, kind: &str, value: &str) -> bool {
        let value = value.to_ascii_lowercase();
        let fits = |emails: &[Glob], ips: &[IpAllowRule]| match kind {
            // Two addresses in one, as in `jo@corp.test@example.com`, are not
            // the one that an entry allows.
            "email-address" => {
                value.matches('@').count() == 1 && emails.iter().any(|glob| glob.is_match(&value))
            }
            "rfc1918-ip" | "cgnat-ip" => parse_ipv4_exact(&value)
                .is_some_and(|ip| ips.iter().any(|rule| rule.matches(ip, &value))),
            _ => false,
        };
        if let Some(privacy) = self.settings.map(|settings| &settings.privacy) {
            if privacy.off.iter().any(|off| off == kind) {
                return false;
            }
            let mut allow = privacy.allow.iter();
            let per_file = self.per_file;
            if allow.any(|allow| per_file && allow.kind == kind && allow.file.is_match(shown_path))
                || fits(&privacy.allow_emails, &privacy.allow_private_ips)
            {
                self.allowed += 1;
                return false;
            }
        }
        if fits(&self.options.allow_emails, &self.options.allow_private_ips) {
            self.allowed_by_options += 1;
            return false;
        }
        true
    }

    /// Judges every private value in the name of the document at `path` and
    /// in the names of its folders.
    fn judge_names(&mut self, path: &TreePath, shown_path: &str) {
        let names = private_names(path);
        let last = names.len() - 1;
        for (i, name) in names.into_iter().enumerate() {
            let place = if i == last {
                Place::FileName
            } else {
                Place::FolderName
            };
            for found in name.found {
                if self.stops(shown_path, found.code, &found.value) {
                    self.findings.push(PrivacyFinding::name(
                        path.clone(),
                        found.category,
                        found.code,
                        place,
                    ));
                }
            }
        }
    }

    /// Judges every private value in the content of the document at `path`.
    fn judge_text(&mut self, path: &TreePath, shown_path: &str, text: &str) {
        for (idx, raw_line) in text.split('\n').enumerate() {
            let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
            // The findings of this line by their start. They never overlap.
            let mut kept: BTreeMap<usize, LineMatch> = BTreeMap::new();
            for m in candidates(line, Words::Apart).into_iter().flatten() {
                let before = kept.range(..m.end).next_back();
                // Only a finding hides another one, not a value that is
                // allowed or whose kind is off.
                if before.is_none_or(|(_, before)| before.end <= m.start)
                    && self.stops(shown_path, m.code, &line[m.start..m.end])
                {
                    kept.insert(m.start, m);
                }
            }
            let (mut column, mut counted) = (1, 0);
            for (start, m) in kept {
                column += line[counted..start].chars().count();
                counted = start;
                self.findings.push(PrivacyFinding::content(
                    path.clone(),
                    idx + 1,
                    column,
                    m.category,
                    m.code,
                    m.redacted,
                ));
            }
        }
    }
}

/// Runs the read-only privacy scanner on the tree at `root`.
///
/// Reads all `.md` and `.markdown` files under `root`, up to a size of
/// [`DEFAULT_MAX_FILE_BYTES`]. When `config` is provided, its `exclude`,
/// `max_file_bytes` and `privacy` count; its `enforce` does not. Symbolic links
/// are never followed, a `root` that is one is refused, and `.git` directories
/// are skipped.
pub fn scan(
    root: &Path,
    config: Option<&Config>,
    extra: &PrivacyOptions,
) -> Result<PrivacyReport, InputError> {
    scan_with_files(root, config, extra).map(|(report, _)| report)
}

/// The first private value in `text`, a file that Lore is about to write: its
/// line and its kind. The text comes from many documents, so only what
/// `lore.yaml` allows everywhere counts: a kind that is off, an allowed
/// address. What it allows in one file, or `allow_paths`, does not.
pub fn first_private_line(text: &str, config: &Config) -> Option<(usize, PrivacyCategory)> {
    let options = PrivacyOptions::default();
    let mut rules = Rules {
        settings: Some(config),
        options: &options,
        findings: Vec::new(),
        allowed: 0,
        allowed_by_options: 0,
        per_file: false,
    };
    rules.judge_text(&TreePath::default(), "", text);
    let first = rules.findings.into_iter().min_by_key(|found| found.line);
    first.map(|found| (found.line, found.category))
}

/// [`scan`], and every file that it came upon, whether it searched it or not.
pub(crate) fn scan_with_files(
    root: &Path,
    config: Option<&Config>,
    extra: &PrivacyOptions,
) -> Result<(PrivacyReport, HashSet<TreePath>), InputError> {
    if is_symlink_path(root) {
        return Err(InputError("the tree is a symbolic link".to_string()));
    }
    let root = fs::canonicalize(root)
        .map_err(|e| InputError(format!("cannot open the tree: {}", cause(e.kind()))))?;
    if !root.is_dir() {
        return Err(InputError("the tree is not a directory".to_string()));
    }

    let max_file_bytes = config.map_or(DEFAULT_MAX_FILE_BYTES, |c| c.max_file_bytes);
    let allow_paths: Vec<&Glob> = config
        .into_iter()
        .flat_map(|c| c.privacy.allow_paths.iter())
        .chain(extra.allow_paths.iter())
        .collect();

    let is_excluded = |path: &TreePath| {
        config.is_some_and(|config| config.is_excluded_from_privacy(&path.display()))
    };

    let tree = walk::walk(&root);
    let mut report = PrivacyReport {
        settings: config.map(|config| config.shown.clone()),
        off: config.map_or_else(Vec::new, |config| config.privacy.off.clone()),
        links: tree.symlinks.iter().filter(|p| !is_excluded(p)).count(),
        ..PrivacyReport::default()
    };
    for (folder, reason) in &tree.unreadable {
        if !is_excluded(folder) {
            report.not_read.push(Unread {
                path: folder.clone(),
                line: None,
                cause: Cause::Folder,
                reason: format!("the folder cannot be read ({reason}), not searched."),
            });
        }
    }

    let mut rules = Rules {
        settings: config,
        options: extra,
        findings: Vec::new(),
        allowed: 0,
        allowed_by_options: 0,
        per_file: true,
    };
    for file in &tree.files {
        let shown = file.path.display();
        let is_markdown = is_markdown_path(&file.path);
        if is_excluded(&file.path) {
            report.excluded += usize::from(is_markdown);
        } else if !is_markdown {
            // The settings file is read, although not searched.
            report.not_markdown += usize::from(shown != CONFIG_FILE);
        } else if allow_paths.iter().any(|g| g.is_match(&shown)) {
            report.skipped += 1;
        } else {
            rules.judge_names(&file.path, &shown);
            match read_text(&tree, file, max_file_bytes, config) {
                Ok(text) => {
                    report.documents += 1;
                    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
                    rules.judge_text(&file.path, &shown, text);
                }
                Err((cause, reason)) => report.not_read.push(Unread {
                    path: file.path.clone(),
                    line: None,
                    cause,
                    reason,
                }),
            }
        }
    }

    rules.findings.sort();
    // Two values of one kind in one name are one finding.
    rules.findings.dedup();
    report.not_read.sort();
    report.findings = rules.findings;
    report.allowed = rules.allowed;
    report.allowed_by_options = rules.allowed_by_options;
    let files = tree.files.into_iter().map(|file| file.path).collect();
    Ok((report, files))
}

/// The text of a file that the walk has found, or why it cannot be searched.
/// Only the file that was opened counts, whatever takes its place.
fn read_text(
    tree: &walk::Tree,
    file: &walk::File,
    max_bytes: u64,
    config: Option<&Config>,
) -> Result<String, (Cause, String)> {
    let unreadable = |e: std::io::Error| {
        let reason = format!(
            "the file cannot be read ({}), not searched.",
            cause(e.kind())
        );
        (Cause::File, reason)
    };
    let file = tree.open(file).map_err(|e| match e {
        NotOpened::Unreadable(e) => unreadable(e),
        NotOpened::NoFile | NotOpened::Exchanged => (Cause::File, CHANGED.to_string()),
    })?;
    let bytes = read_bounded(&file, max_bytes).map_err(|e| match e {
        ReadBounded::NotRegular => (Cause::File, CHANGED.to_string()),
        ReadBounded::TooLarge { .. } => {
            let settings = config.map_or(CONFIG_FILE, |config| &config.shown);
            let settings = one_line(settings);
            let reason = format!(
                "larger than {max_bytes} bytes, not searched. Raise max_file_bytes in {settings}."
            );
            (Cause::TooLarge, reason)
        }
        ReadBounded::Io(e) => unreadable(e),
    })?;
    String::from_utf8(bytes).map_err(|_| (Cause::NotUtf8, "not UTF-8, not searched.".to_string()))
}

pub(crate) fn is_markdown_path(path: &TreePath) -> bool {
    let bytes = path.as_bytes();
    let name = match bytes.iter().rposition(|&b| b == b'/') {
        Some(i) => &bytes[i + 1..],
        None => bytes,
    };
    let Some(dot) = name.iter().rposition(|&b| b == b'.') else {
        return false;
    };
    if dot == 0 {
        return false;
    }
    let ext = &name[dot + 1..];
    ext.eq_ignore_ascii_case(b"md") || ext.eq_ignore_ascii_case(b"markdown")
}

struct LineMatch {
    start: usize,
    end: usize,
    category: PrivacyCategory,
    code: &'static str,
    redacted: String,
}

/// How the words stand among which a private value is looked for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Words {
    /// The running text of a document.
    Apart,
    /// Names, and the messages that repeat them. They join words with `_`, `-`
    /// and `.`, so a value may start or end at any of them, where running text
    /// would not count it.
    Joined,
}

impl Words {
    /// Whether a value may start at `i` because of the sign before it.
    fn may_start(self, bytes: &[u8], i: usize) -> bool {
        self == Words::Joined && i > 0 && matches!(bytes[i - 1], b'_' | b'-' | b'.' | b' ')
    }
}

/// Every private value in one line, a list for each search, secrets first.
/// Each list goes from left to right and its values do not overlap. Those of
/// two lists may.
fn candidates(line: &str, words: Words) -> [Vec<LineMatch>; 5] {
    [
        scan_secrets(line, words),
        scan_tailscale(line, words),
        scan_private_ips(line, words),
        scan_home_paths(line),
        scan_emails(line, words),
    ]
}

/// The private values in one line of a message, apart from the kinds in `off`.
fn joined_values<'a>(text: &str, off: &'a [String]) -> impl Iterator<Item = LineMatch> + 'a {
    let found = candidates(text, Words::Joined).into_iter().flatten();
    found.filter(|m| !off.iter().any(|off| off == m.code))
}

/// The kind of the private value in one line of text, if it holds one. Of
/// several a secret counts first. What the settings allow counts here too.
pub fn private_kind(text: &str) -> Option<PrivacyCategory> {
    joined_values(text, &[]).next().map(|m| m.category)
}

/// The text, or only its kind if it holds a private value.
pub fn hidden(text: &str) -> String {
    match private_kind(text) {
        Some(kind) => format!("[hidden: {}]", kind.as_str()),
        None => text.to_string(),
    }
}

/// `text` with each private value replaced, apart from the kinds in `off`.
/// Values that overlap are hidden as one.
pub(crate) fn conceal(text: &str, off: &[String]) -> String {
    let mut found: Vec<LineMatch> = joined_values(text, off).collect();
    found.sort_by_key(|m| m.start);
    let mut out = String::with_capacity(text.len());
    let mut end = 0;
    for m in found {
        if m.start >= end {
            out.push_str(&text[end..m.start]);
            out.push_str(HIDDEN);
        }
        end = end.max(m.end);
    }
    out.push_str(&text[end..]);
    out
}

/// Whether the link target `target` holds a private value of a kind that is
/// not in `off`, as it is written or behind percent signs.
pub(crate) fn target_is_private(target: &str, off: &[String]) -> bool {
    /// Nobody encodes a target more often without wanting to hide something.
    const ROUNDS: usize = 8;
    let mut text = Cow::Borrowed(target);
    for _ in 0..ROUNDS {
        if joined_values(&text, off).next().is_some() {
            return true;
        }
        match decode_percent(&text) {
            Some(decoded) => text = Cow::Owned(decoded),
            None => return false,
        }
    }
    true
}

/// `text` with every `%40` and the like read as the byte that it stands for,
/// or nothing if there is none.
fn decode_percent(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let digit = |at: usize| char::from(*bytes.get(at)?).to_digit(16);
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match (bytes[i], digit(i + 1), digit(i + 2)) {
            (b'%', Some(high), Some(low)) => {
                out.push((high * 16 + low) as u8);
                i += 3;
            }
            (byte, ..) => {
                out.push(byte);
                i += 1;
            }
        }
    }
    (out.len() < bytes.len()).then(|| String::from_utf8_lossy(&out).into_owned())
}

// ---------------------------------------------------------------------------
// Secrets & private keys
// ---------------------------------------------------------------------------

fn scan_secrets(line: &str, words: Words) -> Vec<LineMatch> {
    let bytes = line.as_bytes();
    let mut out = Vec::new();
    // Before this place no `sk-` begins a key.
    let mut no_key_before = 0;
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'-' if bytes[i..].starts_with(b"-----BEGIN ") => {
                if let Some(end) = match_private_key_header(&bytes[i..]) {
                    out.push(LineMatch {
                        start: i,
                        end: i + end,
                        category: PrivacyCategory::Secret,
                        code: "private-key",
                        redacted: "-----BEGIN [REDACTED] PRIVATE KEY-----".to_string(),
                    });
                    i += end;
                    continue;
                }
            }
            b'g' => {
                if let Some((prefix, code, end)) = match_git_token(bytes, i, words) {
                    out.push(LineMatch {
                        start: i,
                        end,
                        category: PrivacyCategory::Secret,
                        code,
                        redacted: format!("{prefix}[REDACTED]"),
                    });
                    i = end;
                    continue;
                }
            }
            b's' if i >= no_key_before => match match_sk_token(bytes, i, words) {
                Some((end, true)) => {
                    out.push(LineMatch {
                        start: i,
                        end,
                        category: PrivacyCategory::Secret,
                        code: "api-key-sk",
                        redacted: "sk-[REDACTED]".to_string(),
                    });
                    i = end;
                    continue;
                }
                // What is no key has no key in its end either.
                Some((end, false)) => no_key_before = end,
                None => {}
            },
            b'A' => {
                if let Some((prefix, end)) = match_aws_key(bytes, i) {
                    out.push(LineMatch {
                        start: i,
                        end,
                        category: PrivacyCategory::Secret,
                        code: "aws-access-key",
                        redacted: format!("{prefix}[REDACTED]"),
                    });
                    i = end;
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }
    out
}

/// Matches `-----BEGIN [A-Z0-9 ]*PRIVATE KEY( BLOCK)?-----`.
fn match_private_key_header(slice: &[u8]) -> Option<usize> {
    const PREFIX: &[u8] = b"-----BEGIN ";
    const SUFFIX: &[u8] = b"-----";
    if !slice.starts_with(PREFIX) {
        return None;
    }
    let rest = &slice[PREFIX.len()..];
    let mut j = 0;
    while j < rest.len() {
        if rest[j..].starts_with(SUFFIX) {
            let label = &rest[..j];
            if label.ends_with(b"PRIVATE KEY") || label.ends_with(b"PRIVATE KEY BLOCK") {
                return Some(PREFIX.len() + j + SUFFIX.len());
            }
            return None;
        }
        let b = rest[j];
        if !(b.is_ascii_uppercase() || b.is_ascii_digit() || b == b' ') {
            return None;
        }
        j += 1;
    }
    None
}

fn match_git_token(
    bytes: &[u8],
    i: usize,
    words: Words,
) -> Option<(&'static str, &'static str, usize)> {
    let may_start = words.may_start(bytes, i);
    if i > 0 && is_ident_char(bytes[i - 1]) && !may_start {
        return None;
    }
    let rest = &bytes[i..];

    if rest.starts_with(b"github_pat_") {
        let tail_start = i + "github_pat_".len();
        let end = scan_while(bytes, tail_start, |b| {
            b.is_ascii_alphanumeric() || b == b'_'
        });
        if end - tail_start >= 20 {
            return Some(("github_pat_", "github-token", end));
        }
        return None;
    }

    for prefix in ["ghp_", "gho_", "ghu_", "ghs_", "ghr_"] {
        if rest.starts_with(prefix.as_bytes()) {
            let tail_start = i + prefix.len();
            let end = scan_while(bytes, tail_start, |b| b.is_ascii_alphanumeric());
            if end - tail_start >= 20 {
                return Some((prefix, "github-token", end));
            }
            return None;
        }
    }

    if rest.starts_with(b"glpat-") {
        if i > 0 && bytes[i - 1] == b'-' && !may_start {
            return None;
        }
        let tail_start = i + "glpat-".len();
        let end = scan_while(bytes, tail_start, |b| {
            b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
        });
        if end - tail_start >= 20 {
            return Some(("glpat-", "gitlab-token", end));
        }
    }
    None
}

/// The end of the word that begins with `sk-` at `i`, and whether it is a key.
fn match_sk_token(bytes: &[u8], i: usize, words: Words) -> Option<(usize, bool)> {
    let is_joined = i > 0 && (is_ident_char(bytes[i - 1]) || bytes[i - 1] == b'-');
    if is_joined && !words.may_start(bytes, i) {
        return None;
    }
    if !bytes[i..].starts_with(b"sk-") {
        return None;
    }
    let tail_start = i + 3;
    let end = scan_while(bytes, tail_start, |b| {
        b.is_ascii_alphanumeric() || b == b'_' || b == b'-'
    });
    let tail = &bytes[tail_start..end];
    if tail.len() < 20 {
        return Some((end, false));
    }
    // Avoid hyphenated lowercase English slugs while catching all real and
    // synthetic API keys (which contain digits, uppercase, or a long unbroken
    // alphanumeric segment).
    let has_digit = tail.iter().any(u8::is_ascii_digit);
    let has_upper = tail.iter().any(u8::is_ascii_uppercase);
    let max_alnum_run = longest_run(tail, u8::is_ascii_alphanumeric);
    Some((end, has_digit || has_upper || max_alnum_run >= 16))
}

fn match_aws_key(bytes: &[u8], i: usize) -> Option<(&'static str, usize)> {
    if i > 0 && bytes[i - 1].is_ascii_alphanumeric() {
        return None;
    }
    let prefix = if bytes[i..].starts_with(b"AKIA") {
        "AKIA"
    } else if bytes[i..].starts_with(b"ASIA") {
        "ASIA"
    } else {
        return None;
    };
    let end = i + 20;
    if end > bytes.len() {
        return None;
    }
    if !bytes[i + 4..end]
        .iter()
        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
    {
        return None;
    }
    if end < bytes.len() && bytes[end].is_ascii_alphanumeric() {
        return None;
    }
    Some((prefix, end))
}

// ---------------------------------------------------------------------------
// Network: Tailscale domains and private/CGNAT IPv4
// ---------------------------------------------------------------------------

fn scan_tailscale(line: &str, words: Words) -> Vec<LineMatch> {
    const HOST: &[u8] = b".ts.net";
    let bytes = line.as_bytes();
    let mut out = Vec::new();
    // Where the DNS labels begin that go on at `i`.
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        if !is_dns_char(bytes[i]) && bytes[i] != b'.' {
            i += 1;
            start = i;
            continue;
        }
        if bytes[i] == b'.' {
            let end = i + HOST.len();
            if i == start || bytes[i - 1] == b'.' {
                // No label may be empty.
                start = i + 1;
            } else if bytes
                .get(i..end)
                .is_some_and(|host| host.eq_ignore_ascii_case(HOST))
            {
                let next = bytes.get(end);
                let is_host = match words {
                    Words::Joined => !next.is_some_and(|&c| is_dns_char(c)),
                    // Not `foo.ts.net.example.com`, nor a part of a longer word.
                    Words::Apart => {
                        let ends = match next {
                            None => true,
                            Some(&b'.') => !bytes.get(end + 1).is_some_and(|&c| is_dns_char(c)),
                            Some(&c) => !is_dns_char(c) && c != b'_',
                        };
                        ends && (start == 0 || !is_ident_char(bytes[start - 1]))
                            && valid_dns_prefix(&bytes[start..i])
                    }
                };
                if is_host {
                    out.push(LineMatch {
                        start,
                        end,
                        category: PrivacyCategory::Network,
                        code: "tailscale-host",
                        redacted: "[REDACTED].ts.net".to_string(),
                    });
                    i = end;
                    start = end;
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

fn valid_dns_prefix(prefix: &[u8]) -> bool {
    if prefix.is_empty() {
        return false;
    }
    for label in prefix.split(|&b| b == b'.') {
        if label.is_empty() || label.len() > 63 {
            return false;
        }
        if label[0] == b'-' || label[label.len() - 1] == b'-' {
            return false;
        }
        if !label.iter().all(|&b| is_dns_char(b)) {
            return false;
        }
    }
    true
}

fn scan_private_ips(line: &str, words: Words) -> Vec<LineMatch> {
    let bytes = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        // Every RFC 1918 (10/8, 172.16/12, 192.168/16) and CGNAT (100.64/10)
        // IPv4 literal starts with ASCII `'1'`.
        let left_ok = || i == 0 || !is_ip_left_neighbor(bytes[i - 1]) || words.may_start(bytes, i);
        if bytes[i] == b'1' && left_ok() {
            if let Some((ip, end)) = parse_ipv4_at(bytes, i) {
                let right_ok = match bytes.get(end) {
                    _ if words == Words::Joined => true,
                    None => true,
                    Some(&b'.') => !bytes.get(end + 1).is_some_and(u8::is_ascii_alphanumeric),
                    Some(&c) => !c.is_ascii_alphanumeric() && c != b'_',
                };
                if words == Words::Apart {
                    if let Some(extra) = is_rfc_spec_cidr(line, i, ip, end) {
                        i = end + extra;
                        continue;
                    }
                }
                let classified = classify_private_ip(ip).filter(|_| right_ok);
                if let Some((code, redacted)) = classified {
                    out.push(LineMatch {
                        start: i,
                        end,
                        category: PrivacyCategory::Network,
                        code,
                        redacted: redacted.to_string(),
                    });
                    i = end;
                    continue;
                }
            }
        }
        i += 1;
    }
    out
}

fn is_rfc_cidr_boundary_char(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '"' | '\''
                | '\u{2018}'
                | '\u{2019}'
                | '\u{201C}'
                | '\u{201D}'
                | '`'
                | '('
                | ')'
                | '['
                | ']'
                | '<'
                | '>'
                | ','
                | ';'
                | ':'
                | '|'
        )
}

fn is_rfc_spec_cidr(line: &str, start: usize, ip: [u8; 4], end: usize) -> Option<usize> {
    let prefix: &str = match ip {
        [10, 0, 0, 0] => "/8",
        [172, 16, 0, 0] => "/12",
        [192, 168, 0, 0] => "/16",
        [100, 64, 0, 0] => "/10",
        _ => return None,
    };
    let rest = line.get(end..)?;
    let after = rest.strip_prefix(prefix)?;
    let left_ok = match line.get(..start)?.chars().next_back() {
        None => true,
        Some(c) => is_rfc_cidr_boundary_char(c),
    };
    if !left_ok {
        return None;
    }
    let mut after_chars = after.chars();
    let right_ok = match after_chars.next() {
        None => true,
        Some('.') => match after_chars.next() {
            None => true,
            Some(next) => {
                next.is_whitespace()
                    || matches!(
                        next,
                        '"' | '\'' | '\u{2019}' | '\u{201D}' | '`' | ')' | ']' | '>'
                    )
            }
        },
        Some(c) => is_rfc_cidr_boundary_char(c),
    };
    right_ok.then_some(prefix.len())
}

fn is_ip_left_neighbor(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'.' || b == b'_'
}

fn classify_private_ip(ip: [u8; 4]) -> Option<(&'static str, &'static str)> {
    match ip {
        [100, b, _, _] if (64..=127).contains(&b) => Some(("cgnat-ip", "100.[REDACTED]")),
        [10, _, _, _] => Some(("rfc1918-ip", "10.[REDACTED]")),
        [172, b, _, _] if (16..=31).contains(&b) => Some(("rfc1918-ip", "172.[REDACTED]")),
        [192, 168, _, _] => Some(("rfc1918-ip", "192.168.[REDACTED]")),
        _ => None,
    }
}

fn parse_ipv4_exact(s: &str) -> Option<[u8; 4]> {
    let bytes = s.as_bytes();
    let (ip, end) = parse_ipv4_at(bytes, 0)?;
    if end == bytes.len() {
        Some(ip)
    } else {
        None
    }
}

fn parse_ipv4_at(bytes: &[u8], start: usize) -> Option<([u8; 4], usize)> {
    let mut pos = start;
    let mut octets = [0u8; 4];
    for (idx, slot) in octets.iter_mut().enumerate() {
        if idx > 0 {
            if bytes.get(pos) != Some(&b'.') {
                return None;
            }
            pos += 1;
        }
        let d_start = pos;
        while pos < bytes.len() && bytes[pos].is_ascii_digit() && pos - d_start < 4 {
            pos += 1;
        }
        let digits = &bytes[d_start..pos];
        if digits.is_empty() || digits.len() > 3 {
            return None;
        }
        if digits.len() > 1 && digits[0] == b'0' {
            return None;
        }
        let mut value: u16 = 0;
        for &d in digits {
            value = value * 10 + u16::from(d - b'0');
        }
        if value > 255 {
            return None;
        }
        *slot = value as u8;
    }
    Some((octets, pos))
}

// ---------------------------------------------------------------------------
// Local workstation home paths
// ---------------------------------------------------------------------------

fn scan_home_paths(line: &str) -> Vec<LineMatch> {
    let bytes = line.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'/' && (i == 0 || !is_path_left_neighbor(bytes[i - 1])) {
            if let Some((code, redacted, end)) = match_unix_home(line, i) {
                out.push(LineMatch {
                    start: i,
                    end,
                    category: PrivacyCategory::Path,
                    code,
                    redacted: redacted.to_string(),
                });
                i = end;
                continue;
            }
        } else if bytes[i].is_ascii_alphabetic()
            && bytes.get(i + 1) == Some(&b':')
            && (i == 0 || !is_path_left_neighbor(bytes[i - 1]))
        {
            if let Some(end) = match_windows_home(line, i) {
                out.push(LineMatch {
                    start: i,
                    end,
                    category: PrivacyCategory::Path,
                    code: "windows-home-path",
                    redacted: "<drive>:\\Users\\[REDACTED]\\".to_string(),
                });
                i = end;
                continue;
            }
        }
        i += 1;
    }
    out
}

fn is_path_left_neighbor(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'.' || b == b'_' || b == b'-'
}

/// Outside ASCII a name may hold letters, combining marks and joiners, so
/// everything counts except white space and common punctuation.
fn is_username_char(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
    }
    !c.is_whitespace()
        && !matches!(c,
            '\u{80}'..='\u{9f}'                          // control characters
            | '\u{ab}' | '\u{bb}'                        // angle quotes
            | '\u{2010}'..='\u{205e}'                    // dashes, quotes, ellipsis
            | '\u{3001}'..='\u{3003}' | '\u{3008}'..='\u{3011}' | '\u{3014}'..='\u{301f}'
            | '\u{ff01}'..='\u{ff0f}' | '\u{ff1a}'..='\u{ff20}' // full-width marks
            | '\u{ff3b}'..='\u{ff3d}' | '\u{ff5b}'..='\u{ff65}')
}

/// The end of the user name starting at `start`, unless it is empty, `.` or
/// `..`, and the character after it, if any.
fn match_username(line: &str, start: usize) -> Option<(usize, Option<char>)> {
    let rest = &line[start..];
    let len = rest.find(|c| !is_username_char(c)).unwrap_or(rest.len());
    if matches!(&rest[..len], "" | "." | "..") {
        return None;
    }
    Some((start + len, rest[len..].chars().next()))
}

fn match_unix_home(line: &str, i: usize) -> Option<(&'static str, &'static str, usize)> {
    let bytes = line.as_bytes();
    let (prefix_len, code, redacted) = if bytes[i..].starts_with(b"/Users/") {
        (7, "macos-home-path", "/Users/[REDACTED]/")
    } else if bytes[i..].starts_with(b"/home/") {
        (6, "linux-home-path", "/home/[REDACTED]/")
    } else {
        return None;
    };
    let (user_end, next) = match_username(line, i + prefix_len)?;
    let end = match next {
        Some('/') => user_end + 1,
        Some(c) if !is_path_terminator(c) => return None,
        _ => user_end,
    };
    Some((code, redacted, end))
}

fn match_windows_home(line: &str, i: usize) -> Option<usize> {
    let bytes = line.as_bytes();
    // The end of the separator at `at`: `/`, `\` or an escaped `\\`.
    let after_separator = |at: usize| match bytes.get(at..)? {
        [b'\\', b'\\', ..] => Some(at + 2),
        [b'\\' | b'/', ..] => Some(at + 1),
        _ => None,
    };
    let users = after_separator(i + 2)?;
    if !bytes.get(users..users + 5)?.eq_ignore_ascii_case(b"users") {
        return None;
    }
    let after_users = after_separator(users + 5)?;

    let (user_end, next) = match_username(line, after_users)?;
    match next {
        Some('\\' | '/') => Some(user_end + 1),
        Some(c) if !is_path_terminator(c) => None,
        _ => Some(user_end),
    }
}

/// Outside ASCII, whatever cannot be in a user name ends the path.
fn is_path_terminator(c: char) -> bool {
    !c.is_ascii()
        || c.is_ascii_whitespace()
        || matches!(
            c,
            '"' | '\'' | '`' | ')' | ']' | '>' | ',' | ';' | ':' | '}'
        )
}

// ---------------------------------------------------------------------------
// Email addresses
// ---------------------------------------------------------------------------

/// Finds each address as a whole, so that a shorter one that is allowed does
/// not let it pass, and no part of it is left in a message.
fn scan_emails(line: &str, words: Words) -> Vec<LineMatch> {
    let mut out: Vec<LineMatch> = Vec::new();
    for (at, _) in line.match_indices('@') {
        let last_end = out.last().map_or(0, |last| last.end);
        let Some(start) = email_start(line, at, last_end) else {
            continue;
        };
        let Some(end) = email_end(line.as_bytes(), at + 1, words) else {
            continue;
        };
        let domain = line[at + 1..end].to_ascii_lowercase();
        // Skip Tailscale hosts (`ssh user@box.ts.net`, already reported as
        // `network/tailscale-host`), retina asset filenames (`icon@2x.png`),
        // units of systemd (`user@1000.service`), and built-in sample domains.
        if domain.ends_with(".ts.net")
            || is_retina_asset(&domain)
            || is_systemd_unit(&domain)
            || is_sample_email_domain(&domain)
            || is_github_noreply_exempt(line, last_end, start, at, &domain)
        {
            continue;
        }
        match out.last_mut() {
            // `jo@corp.test@example.com`
            Some(last) if start < last.end => last.end = end,
            _ => out.push(LineMatch {
                start,
                end,
                category: PrivacyCategory::Email,
                code: "email-address",
                redacted: "[REDACTED]@[REDACTED]".to_string(),
            }),
        }
    }
    out
}

/// Where the address begins whose `@` stands at `at`. The address before it
/// ends at `last_end`.
fn email_start(line: &str, at: usize, last_end: usize) -> Option<usize> {
    let mut start = at;
    let mut before = line[..at].char_indices().rev().peekable();
    while let Some((i, c)) = before.next() {
        // A quote or another sign belongs to it only between two letters, as in
        // `o'neil@example.com`. Else it stands around the address.
        let is_inside = matches!(c, '\'' | '!' | '#' | '$' | '&' | '^' | '~')
            && start < at
            && i != last_end
            && before.peek().is_some_and(|&(_, c)| is_email_local_char(c));
        if !is_email_local_char(c) && !is_inside {
            break;
        }
        start = i;
    }
    // Points before an address belong to the sentence.
    start += line[start..at].bytes().take_while(|&b| b == b'.').count();
    (start < at).then_some(start)
}

/// Where the address ends whose domain begins at `from`. Among joined words
/// the longest domain counts, as in `jo@corp.test_old` or `jo@corp.test.2024`.
fn email_end(bytes: &[u8], from: usize, words: Words) -> Option<usize> {
    let mut end = scan_while(bytes, from, |b| is_dns_char(b) || b == b'.');
    // Trim trailing sentence punctuation `.` (e.g. `Mail a@example.com.`).
    while end > from && bytes[end - 1] == b'.' {
        end -= 1;
    }
    let is_last =
        |label: &[u8]| (2..=24).contains(&label.len()) && label.iter().all(u8::is_ascii_alphabetic);
    let mut longest = None;
    let mut start = from;
    for label in bytes[from..end].split(|&b| b == b'.') {
        let label_end = start + label.len();
        if start > from {
            // `jo@corp.test-old`
            let word = label.split(|&b| b == b'-').next().unwrap_or_default();
            if words == Words::Joined && is_last(word) {
                longest = Some(start + word.len());
            }
        }
        let is_label = (1..=63).contains(&label.len())
            && !label.starts_with(b"-")
            && !label.ends_with(b"-")
            && label_end - from <= 253;
        if !is_label {
            break;
        }
        if start > from && is_last(label) {
            longest = Some(label_end);
        }
        start = label_end + 1;
    }
    match words {
        Words::Joined => longest,
        // Not `a@example.com_x`.
        Words::Apart => longest.filter(|&l| l == end && bytes.get(end) != Some(&b'_')),
    }
}

fn is_email_local_char(c: char) -> bool {
    if c.is_ascii() {
        return c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '%' | '+' | '-');
    }
    // Outside ASCII letters, digits and the marks on them, but no sign such as
    // an arrow or an emoji. Some signs count as letters or numbers, such as a
    // letter in a circle.
    let is_sign = matches!(c,
        '\u{80}'..='\u{bf}'
        | '\u{2000}'..='\u{2bff}'
        | '\u{3200}'..='\u{33ff}'
        | '\u{1f000}'..='\u{1faff}');
    // The standard library does not tell marks from signs.
    let is_mark = matches!(c,
        '\u{300}'..='\u{36f}'
        | '\u{591}'..='\u{5c7}'
        | '\u{610}'..='\u{61a}' | '\u{64b}'..='\u{65f}' | '\u{6d6}'..='\u{6ed}'
        | '\u{900}'..='\u{963}' | '\u{966}'..='\u{109f}' // scripts of India and its neighbours
        | '\u{1780}'..='\u{17d3}'
        | '\u{1ab0}'..='\u{1aff}' | '\u{1dc0}'..='\u{1dff}' | '\u{fe20}'..='\u{fe2f}');
    !is_sign && (c.is_alphanumeric() || is_mark)
}

fn is_retina_asset(domain_lower: &str) -> bool {
    let Some((scale, ext)) = domain_lower.split_once('.') else {
        return false;
    };
    let Some(digits) = scale.strip_suffix('x') else {
        return false;
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    matches!(ext, "png" | "jpg" | "jpeg" | "gif" | "svg" | "webp" | "ico")
}

/// Whether the part after `@` ends in a kind of systemd unit, as in
/// `getty@tty1.service`. None of these kinds is a top-level domain.
fn is_systemd_unit(domain_lower: &str) -> bool {
    let Some((_, kind)) = domain_lower.rsplit_once('.') else {
        return false;
    };
    matches!(
        kind,
        "service"
            | "socket"
            | "device"
            | "mount"
            | "automount"
            | "swap"
            | "target"
            | "path"
            | "timer"
            | "slice"
            | "scope"
    )
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn is_dns_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-'
}

fn is_ident_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn scan_while(bytes: &[u8], start: usize, pred: impl Fn(u8) -> bool) -> usize {
    let mut pos = start;
    while pos < bytes.len() && pred(bytes[pos]) {
        pos += 1;
    }
    pos
}

fn longest_run(bytes: &[u8], pred: impl Fn(&u8) -> bool) -> usize {
    let mut best = 0;
    let mut cur = 0;
    for b in bytes {
        if pred(b) {
            cur += 1;
            if cur > best {
                best = cur;
            }
        } else {
            cur = 0;
        }
    }
    best
}

/// If `path` lies at or below the current user's home folder, returns the
/// relative path inside that home folder (empty when `path` is the home folder
/// itself). Never matches `/`.
pub(crate) fn strip_own_home(path: &Path) -> Option<PathBuf> {
    let home = std::env::home_dir()?;
    let mut prefixes = Vec::with_capacity(2);
    if home.parent().is_some() {
        prefixes.push(home.clone());
    }
    if let Ok(canon) = home.canonicalize() {
        if canon.parent().is_some() && !prefixes.contains(&canon) {
            prefixes.push(canon);
        }
    }
    for prefix in prefixes {
        if let Ok(rest) = path.strip_prefix(&prefix) {
            return Some(rest.to_path_buf());
        }
    }
    None
}

/// Masks any private segment or home user name in `path`, checking both the
/// literal spelling and percent-decoded forms (up to 8 rounds, matching
/// [`target_is_private`]). Returns `(masked, changed)`.
pub(crate) fn mask_path_with_percent(path: &str) -> (String, bool) {
    let masked = show_names(Paths::Revealed, &TreePath::from(path), &[], true);
    let changed = masked != path;
    (masked, changed)
}

/// How an error or message names a native path: the current user's home folder
/// is written as `~` so no user name appears, while another person's home
/// folder and any other private name stay hidden.
pub fn show_native_path(paths: Paths, path: &Path) -> String {
    if paths == Paths::Redacted {
        return redact_bytes(path.as_os_str().as_encoded_bytes());
    }
    if let Some(rest) = strip_own_home(path) {
        if rest.as_os_str().is_empty() {
            return "~".to_string();
        }
        let shown = show_path(
            paths,
            &TreePath::from_bytes(rest.as_os_str().as_encoded_bytes().to_vec()),
        );
        return format!("~/{shown}");
    }
    show_path(
        paths,
        &TreePath::from_bytes(path.as_os_str().as_encoded_bytes().to_vec()),
    )
}

/// How an error shows a value the user wrote where a path or a private value
/// may stand.
pub fn show_value(paths: Paths, value: &str) -> String {
    show_path(paths, &TreePath::from(value))
}

/// Whether a word that should be a plain name, such as a config key or an
/// option, is a path or holds a private value.
pub fn may_be_private(word: &str) -> bool {
    word.contains(['/', '\\']) || private_kind(word).is_some()
}

/// A path as an error shows it: whatever the settings say, each name with a
/// private value and the user name of a home path stay hidden.
fn show_path(paths: Paths, path: &TreePath) -> String {
    show_names(paths, path, &[], true)
}

/// How `path` is shown, with each file or folder name hidden that holds a
/// private value of a kind that is not in `off`. With `homes` also the name
/// behind `Users` or `home`, which in a tree may be an ordinary folder.
pub(crate) fn show_names(paths: Paths, path: &TreePath, off: &[String], homes: bool) -> String {
    if paths == Paths::Redacted {
        return redact_bytes(path.as_bytes());
    }
    let is_on = |code: &str| !off.iter().any(|off| off == code);
    let hides_homes = homes && HOME_KINDS.into_iter().any(is_on);
    let shown: Vec<String> = private_names(path)
        .into_iter()
        .map(|name| {
            let stem = match name.shown.rfind('.') {
                Some(dot) if name.is_markdown => &name.shown[..dot],
                _ => name.shown.as_str(),
            };
            let is_private = name.found.iter().any(|found| is_on(found.code))
                || (name.shown.contains('%') && target_is_private(stem, off));
            if !(is_private || hides_homes && name.is_home_user) {
                name.shown
            } else if name.is_markdown {
                format!("{HIDDEN}.md")
            } else {
                HIDDEN.to_string()
            }
        })
        .collect();
    let joined = shown.join("/");
    if joined.contains('%') && target_is_private(&joined, off) {
        HIDDEN.to_string()
    } else {
        joined
    }
}

/// The kinds of a home path.
const HOME_KINDS: [&str; 3] = ["macos-home-path", "linux-home-path", "windows-home-path"];

/// One name of a path.
struct Name {
    shown: String,
    /// The private values that the name holds.
    found: Vec<NameMatch>,
    /// Whether it stands where a home path has its user name.
    is_home_user: bool,
    is_markdown: bool,
}

/// A private value in a name.
struct NameMatch {
    category: PrivacyCategory,
    code: &'static str,
    value: String,
}

/// The names of `path`, with the private values in each.
fn private_names(path: &TreePath) -> Vec<Name> {
    let names: Vec<&[u8]> = path.as_bytes().split(|&b| b == b'/').collect();
    // A Windows path may mix both separators, so its user name may stand in one
    // name and its drive in an earlier one.
    let whole: Vec<Cow<str>> = names.iter().map(|n| String::from_utf8_lossy(n)).collect();
    let whole = whole.join("\\");
    let mut homes = scan_home_paths(&whole).into_iter().peekable();
    let mut end = 0;

    let mut out = Vec::with_capacity(names.len());
    for (i, &name) in names.iter().enumerate() {
        let name_path = TreePath::from_bytes(name.to_vec());
        let shown = name_path.display().into_owned();
        // In a file name the ending is no part of a value: `jo@v2.md` holds
        // no address.
        let is_markdown = i + 1 == names.len() && is_markdown_path(&name_path);
        let stem = match shown.rfind('.') {
            Some(dot) if is_markdown => &shown[..dot],
            _ => shown.as_str(),
        };
        let found_in = |text: &str, m: LineMatch| NameMatch {
            category: m.category,
            code: m.code,
            value: text[m.start..m.end].to_string(),
        };
        let mut found: Vec<NameMatch> = candidates(stem, Words::Joined)
            .into_iter()
            .flatten()
            .filter(|m| m.category != PrivacyCategory::Path)
            .map(|m| found_in(stem, m))
            .collect();
        // The user name decides to which name a home path belongs. A separator
        // may stand behind it.
        end += String::from_utf8_lossy(name).len() + 1;
        while let Some(home) = homes.next_if(|home| home.end <= end) {
            found.push(found_in(&whole, home));
        }
        out.push(Name {
            is_home_user: !is_markdown && is_home_user(&names[..i], name),
            shown,
            found,
            is_markdown,
        });
    }
    out
}

/// Whether `name` is the user folder of a home path, given the names before
/// it. The root of the tree counts as the root of the disk, since a copied
/// home folder may be the tree.
fn is_home_user(before: &[&[u8]], name: &[u8]) -> bool {
    let Some((&homes, above)) = before.split_last() else {
        return false;
    };
    let parent = above.last().copied().unwrap_or_default();
    let starts_a_path = !parent.last().is_some_and(|&b| is_path_left_neighbor(b));
    let on_a_drive = parent.ends_with(b":") && homes.eq_ignore_ascii_case(b"users");
    let is_name = !matches!(name, b"" | b"." | b"..");
    is_name && starts_a_path && (homes == b"Users" || homes == b"home" || on_a_drive)
}

fn plural(n: usize) -> &'static str {
    if n == 1 {
        ""
    } else {
        "s"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scan_single(text: &str, allow_emails: &[&str], allow_ips: &[&str]) -> Vec<PrivacyFinding> {
        let options = PrivacyOptions {
            allow_emails: allow_emails
                .iter()
                .map(|p| PrivacyOptions::parse_email_pattern(p).unwrap())
                .collect(),
            allow_private_ips: allow_ips
                .iter()
                .map(|p| PrivacyOptions::parse_ip_rule(p).unwrap())
                .collect(),
            allow_paths: Vec::new(),
        };
        let mut rules = rules(None, &options);
        rules.judge_text(&TreePath::from("doc.md"), "doc.md", text);
        rules.findings.sort();
        rules.findings
    }

    fn rules<'a>(settings: Option<&'a Config>, options: &'a PrivacyOptions) -> Rules<'a> {
        Rules {
            settings,
            options,
            findings: Vec::new(),
            allowed: 0,
            allowed_by_options: 0,
            per_file: true,
        }
    }

    /// The kinds found in the names of `path`, with their places.
    fn in_names(settings: Option<&Config>, path: &str) -> Vec<(&'static str, Place)> {
        let options = PrivacyOptions::default();
        let mut rules = rules(settings, &options);
        rules.judge_names(&TreePath::from(path), path);
        rules.findings.iter().map(|f| (f.code, f.place)).collect()
    }

    #[test]
    fn privacy_11_private_values_in_names_are_found_with_their_kind() {
        let token = format!("{}{}", "ghp_", "A1b2C3d4E5f6G7h8I9j0K1l2");
        for (path, code, place) in [
            ("a/jo@corp.test.md", "email-address", Place::FileName),
            (
                "a/mail_jo@corp.test_old.md",
                "email-address",
                Place::FileName,
            ),
            ("jo@corp.test/a.md", "email-address", Place::FolderName),
            ("server_10.1.2.3_notes.md", "rfc1918-ip", Place::FileName),
            ("100.64.1.2/a.md", "cgnat-ip", Place::FolderName),
            ("box.tail0test.ts.net.md", "tailscale-host", Place::FileName),
            (&format!("old_{token}.md"), "github-token", Place::FileName),
        ] {
            assert_eq!(in_names(None, path), [(code, place)], "{path}");
        }
        for path in [
            "guides/setup.md",
            "guides/release-10.2.md",
            "notes/crate@v2.md",
            "home/garden/a.md",
            "Users/guide/a.md",
        ] {
            assert_eq!(in_names(None, path), [], "{path}");
        }
    }

    #[test]
    fn an_allowed_address_in_a_name_allows_no_longer_one() {
        let text = "types: {doc: {}}\nprivacy: {allow_emails: ['*@example.com']}\n";
        let settings = Config::parse(text).unwrap();
        for path in ["docs@example.com.md", "to_docs@example.com_old.md"] {
            assert_eq!(in_names(Some(&settings), path), [], "{path}");
        }
        let longer = "docs@example.com.corp.test.md";
        assert_eq!(
            in_names(Some(&settings), longer),
            [("email-address", Place::FileName)]
        );
    }

    #[test]
    fn an_entry_allows_only_the_whole_address() {
        let text = "types: {doc: {}}\nprivacy: {allow_emails: [bob@corp.test]}\n";
        let settings = Config::parse(text).unwrap();
        for path in ["bob@corp.test.md", "bob@corp.test_old.md"] {
            assert_eq!(in_names(Some(&settings), path), [], "{path}");
        }
        for path in [
            "alice_bob@corp.test.md",
            "o'bob@corp.test.md",
            "zo\u{eb}bob@corp.test.md",
            "bob@corp.test.org.md",
        ] {
            let found = in_names(Some(&settings), path);
            assert_eq!(found, [("email-address", Place::FileName)], "{path}");
        }
    }

    #[test]
    fn an_address_is_found_as_a_whole() {
        let allowed = ["neil@corp.test", "bob@corp.test", "b@corp.test"];
        let long = format!("{}bob@corp.test", "x".repeat(70));
        for (address, column) in [
            ("o'neil@corp.test", 5),
            ("o#neil@corp.test", 5),
            ("zo\u{eb}bob@corp.test", 5),
            (".o'neil@corp.test", 6),
            ("a@mail.test@corp.test", 5),
            (&long, 5),
        ] {
            let found = scan_single(&format!("ask {address}, please"), &allowed, &[]);
            let columns: Vec<_> = found.iter().map(|f| f.column).collect();
            assert_eq!(columns, [Some(column)], "{address}");
            let shown = conceal(&format!("ask {address}, please"), &[]);
            let point = if address.starts_with('.') { "." } else { "" };
            assert_eq!(shown, format!("ask {point}[hidden], please"));
        }
        // Quotes and signs around an address are no part of it.
        for text in [
            "'neil@corp.test'",
            "a='neil@corp.test'",
            "['neil@corp.test','bob@corp.test']",
            "neil@corp.test&bob@corp.test",
            "#bob@corp.test",
            "...bob@corp.test",
            "\u{1f600}bob@corp.test",
            "\u{2709}\u{fe0f}bob@corp.test",
            "\u{1f170}bob@corp.test",
            "\u{2460}bob@corp.test",
            "\u{2192}bob@corp.test",
            "\u{a9}bob@corp.test",
        ] {
            assert_eq!(scan_single(text, &allowed, &[]), [], "{text}");
        }
        // Letters of any script, with their marks, are.
        for before in ["zoe\u{308}", "\u{915}\u{94d}", "\u{6e2c}"] {
            let found = scan_single(&format!("{before}bob@corp.test"), &allowed, &[]);
            assert_eq!(found.len(), 1, "{before}");
            assert_eq!(found[0].column, Some(1), "{before}");
        }
    }

    #[test]
    fn what_is_switched_off_or_allowed_hides_no_other_finding() {
        let text = "see /home/10.1.2.3/notes";
        let kinds = |privacy: &str| {
            let text_of = format!("types: {{doc: {{}}}}\nprivacy: {privacy}\n");
            let settings = Config::parse(&text_of).unwrap();
            let options = PrivacyOptions::default();
            let mut rules = rules(Some(&settings), &options);
            rules.judge_text(&TreePath::from("a.md"), "a.md", text);
            let codes: Vec<_> = rules.findings.iter().map(|f| f.code).collect();
            codes
        };
        assert_eq!(kinds("{}"), ["rfc1918-ip"]);
        for privacy in [
            "{off: [rfc1918-ip]}",
            "{allow_private_ips: [10.1.2.3]}",
            "{allow: [{file: a.md, kind: rfc1918-ip}]}",
        ] {
            assert_eq!(kinds(privacy), ["linux-home-path"], "{privacy}");
        }
        let off = ["rfc1918-ip".to_string()];
        assert_eq!(conceal(text, &off), "see [hidden]notes");
    }

    #[test]
    fn no_entry_for_one_file_lets_a_value_into_a_written_file() {
        let text = "# Plans\n\nserver 10.1.2.3\n";
        for file in ["'*'", "'**'", "'*.md'", "''"] {
            let settings = format!(
                "types: {{doc: {{}}}}\nprivacy: {{allow: [{{file: {file}, kind: rfc1918-ip}}]}}\n"
            );
            let Ok(settings) = Config::parse(&settings) else {
                continue;
            };
            let found = first_private_line(text, &settings);
            assert_eq!(found.map(|(line, _)| line), Some(3), "{file}");
        }
        let off = Config::parse("types: {doc: {}}\nprivacy: {off: [rfc1918-ip]}\n").unwrap();
        assert_eq!(first_private_line(text, &off), None);
    }

    #[test]
    fn a_long_line_with_many_addresses_takes_no_long_time() {
        const COUNT: usize = 20_000;
        let started = std::time::Instant::now();
        let is_in_time = |what: &str| {
            let elapsed = started.elapsed();
            assert!(elapsed.as_secs() < 5, "{what}: {elapsed:?}");
        };
        let findings = scan_single(&"\u{e4} jo@corp.test ".repeat(4 * COUNT), &[], &[]);
        let columns = findings.iter().map(|f| f.column.unwrap());
        assert!(columns.eq((0..4 * COUNT).map(|i| i * 15 + 3)));
        is_in_time("addresses");
        for part in ["sk-", ".ts.net.", "a@1.", "jo@corp.test/"] {
            conceal(&part.repeat(COUNT), &[]);
            is_in_time(part);
            show_value(Paths::Revealed, &part.repeat(COUNT));
            is_in_time(part);
        }
    }

    #[test]
    fn a_value_is_hidden_in_a_message_where_a_name_would_hide_it() {
        let token = format!("{}{}", "ghp_", "A1b2C3d4E5f6G7h8I9j0K1l2");
        for (text, shown) in [
            ("owner@corp.test_old", "[hidden]_old"),
            ("owner@corp.test-old", "[hidden]-old"),
            ("host_10.1.2.3_old", "host_[hidden]_old"),
            ("box.tail0test.ts.net_old", "[hidden]_old"),
            (&format!("old_{token}"), "old_[hidden]"),
        ] {
            let said = format!("{text} stands twice");
            assert_eq!(conceal(&said, &[]), format!("{shown} stands twice"));
            assert!(!in_names(None, &format!("{text}.md")).is_empty(), "{text}");
        }
    }

    #[test]
    fn a_private_value_in_a_message_is_replaced() {
        let off = |kinds: &[&str]| {
            kinds
                .iter()
                .map(|kind| kind.to_string())
                .collect::<Vec<_>>()
        };
        let text = "ask jo@corp.test on 10.1.2.3, not here";
        assert_eq!(conceal(text, &[]), "ask [hidden] on [hidden], not here");
        assert_eq!(
            conceal(text, &off(&["email-address"])),
            "ask jo@corp.test on [hidden], not here"
        );
        let plain = "guides/a.md not found";
        assert_eq!(conceal(plain, &[]), plain);
    }

    #[test]
    fn g35_the_kind_of_a_private_value_in_one_line() {
        let token = format!("{}{}", "ghp_", "A1b2C3d4E5f6G7h8I9j0K1l2");
        for (text, kind) in [
            (token.clone(), Some(PrivacyCategory::Secret)),
            (
                format!("jo.test@corp.test {token}"),
                Some(PrivacyCategory::Secret),
            ),
            (
                "ask jo.test@corp.test".to_string(),
                Some(PrivacyCategory::Email),
            ),
            ("on 10.1.2.3".to_string(), Some(PrivacyCategory::Network)),
            ("/Users/jo/a.pdf".to_string(), Some(PrivacyCategory::Path)),
            ("the battery, 2026-06-01".to_string(), None),
            (String::new(), None),
        ] {
            assert_eq!(private_kind(&text), kind, "{text}");
        }
    }

    #[test]
    fn detects_tailscale_cgnat_and_rfc1918_and_skips_public_or_doc_ips() {
        let text = "\
Tailscale: https://macbook.tail0test.ts.net:8443/status
Also ssh ops@box.ts.net.
CGNAT: 100.64.0.1 and 100.127.255.254
Not CGNAT: 100.63.0.1 and 100.128.0.1
RFC1918: 10.0.0.1, 172.16.4.2, 172.31.255.1, 192.168.10.20
Not RFC1918: 172.15.0.1, 172.32.0.1, 127.0.0.1, 192.0.2.1, 203.0.113.8
Version: 10.0.0.1.2 and v10.0.0.1
Not tailscale: notts.net and foo.ts.net.example.com
";
        let findings = scan_single(text, &[], &[]);
        let summary: Vec<(&str, &str, Option<&str>)> = findings
            .iter()
            .map(|f| (f.category.as_str(), f.code, f.redacted.as_deref()))
            .collect();
        assert_eq!(
            summary,
            vec![
                ("network", "tailscale-host", Some("[REDACTED].ts.net")),
                ("network", "tailscale-host", Some("[REDACTED].ts.net")),
                ("network", "cgnat-ip", Some("100.[REDACTED]")),
                ("network", "cgnat-ip", Some("100.[REDACTED]")),
                ("network", "rfc1918-ip", Some("10.[REDACTED]")),
                ("network", "rfc1918-ip", Some("172.[REDACTED]")),
                ("network", "rfc1918-ip", Some("172.[REDACTED]")),
                ("network", "rfc1918-ip", Some("192.168.[REDACTED]")),
            ]
        );
    }

    #[test]
    fn ip_allowlist_supports_exact_glob_and_cidr() {
        let text = "IPs: 10.0.0.1, 10.0.0.2, 192.168.5.10, 100.64.2.5\n";
        let findings = scan_single(text, &[], &["10.0.0.1", "192.168.5.*", "100.64.0.0/16"]);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].code, "rfc1918-ip");
        assert_eq!(findings[0].column, Some(16));

        assert!(IpAllowRule::parse("10.0.0.0/33").is_err());
        assert!(IpAllowRule::parse("999.0.0.1/8").is_err());
        assert!(IpAllowRule::parse("").is_err());
    }

    #[test]
    fn detects_local_home_paths_and_ignores_placeholders_and_urls() {
        let text = "\
macOS: /Users/alice/workspace/repo
Linux: PATH=/home/bob/bin
Windows: C:\\Users\\carol\\Documents
Windows escaped: D:\\\\Users\\\\dave\\\\code
File URL: file:///Users/erin/notes.md
Placeholders: /Users/<name>/ /home/$USER/ C:\\Users\\<name>\\
Web URL: https://example.com/Users/notlocal/ and https://example.com/home/page/
";
        let findings = scan_single(text, &[], &[]);
        let codes: Vec<(usize, &str, Option<&str>)> = findings
            .iter()
            .map(|f| (f.line, f.code, f.redacted.as_deref()))
            .collect();
        assert_eq!(
            codes,
            vec![
                (1, "macos-home-path", Some("/Users/[REDACTED]/")),
                (2, "linux-home-path", Some("/home/[REDACTED]/")),
                (
                    3,
                    "windows-home-path",
                    Some("<drive>:\\Users\\[REDACTED]\\")
                ),
                (
                    4,
                    "windows-home-path",
                    Some("<drive>:\\Users\\[REDACTED]\\")
                ),
                (5, "macos-home-path", Some("/Users/[REDACTED]/")),
            ]
        );
        // Never leaks usernames.
        for f in &findings {
            let r = f.redacted.as_deref().unwrap_or("");
            for name in ["alice", "bob", "carol", "dave", "erin"] {
                assert!(!r.contains(name), "leaked `{name}` in `{r}`");
            }
        }
    }

    #[test]
    fn detects_windows_home_paths_with_mixed_separators() {
        let text = "\
C:\\Users/jotest/docs
C:/Users\\jotest\\docs
D:\\\\users/jotest\\docs
C:/Users\\\\jotest
Placeholder: C:\\Users/<name>/docs
";
        let findings = scan_single(text, &[], &[]);
        let found: Vec<(usize, &str, Option<&str>)> = findings
            .iter()
            .map(|f| (f.line, f.code, f.redacted.as_deref()))
            .collect();
        let shown = Some("<drive>:\\Users\\[REDACTED]\\");
        assert_eq!(
            found,
            [1, 2, 3, 4].map(|line| (line, "windows-home-path", shown))
        );
    }

    #[test]
    fn detects_home_paths_with_non_ascii_user_names() {
        // Precomposed, decomposed, CJK, Devanagari with a virama, Windows.
        let text = "\
/Users/zo\u{eb}test/docs
/home/zoe\u{308}test/docs
/home/\u{6e2c}\u{8a66}/docs
/home/\u{92a}\u{930}\u{940}\u{915}\u{94d}\u{937}\u{93e}/docs
C:\\Users\\zo\u{eb}test\\Documents
\u{201c}/home/zo\u{eb}test\u{201d}
Placeholders: /Users/\u{2026}/ and /home/\u{ab}name\u{bb}/
";
        let findings = scan_single(text, &[], &[]);
        let codes: Vec<(usize, &str)> = findings.iter().map(|f| (f.line, f.code)).collect();
        assert_eq!(
            codes,
            vec![
                (1, "macos-home-path"),
                (2, "linux-home-path"),
                (3, "linux-home-path"),
                (4, "linux-home-path"),
                (5, "windows-home-path"),
                (6, "linux-home-path"),
            ]
        );
    }

    #[test]
    fn detects_secrets_and_redacts_all_secret_payloads() {
        // Construct synthetic secret literals dynamically so source scanners
        // never mistake test fixtures for real credentials.
        let ghp = format!("{}{}", "ghp_", "0123456789abcdefghij0123456789ABCDEF");
        let gho = format!("{}{}", "gho_", "zyxwvutsrqponmlkjihg9876543210FEDCBA");
        let pat = format!("{}{}", "github_pat_", "11AAAAAA00000000000000_bbbbbbbbbbbb");
        let glp = format!("{}{}", "glpat-", "abc123DEF456ghi789JKL012");
        let sk = format!("{}{}", "sk-", "proj-AbCdEf0123456789GhIjKlMnOpQr");
        let aws = format!("{}{}", "AKIA", "0123456789ABCDEF");
        let pem = format!("{}{}", "-----BEGIN RSA ", "PRIVATE KEY-----");
        let safe_slug = format!("{}{}", "sk-", "this-is-just-a-lowercase-heading-slug");

        let text = format!(
            "\
url: https://{ghp}@github.com/org/repo
oauth: {gho}
fine: {pat}
gitlab: {glp}
api: {sk}
aws: {aws}
{pem}
safe slug: {safe_slug}
"
        );

        let findings = scan_single(&text, &[], &[]);
        let summary: Vec<(usize, &str, &str, Option<&str>)> = findings
            .iter()
            .map(|f| (f.line, f.category.as_str(), f.code, f.redacted.as_deref()))
            .collect();
        assert_eq!(
            summary,
            vec![
                (1, "secret", "github-token", Some("ghp_[REDACTED]")),
                (2, "secret", "github-token", Some("gho_[REDACTED]")),
                (3, "secret", "github-token", Some("github_pat_[REDACTED]")),
                (4, "secret", "gitlab-token", Some("glpat-[REDACTED]")),
                (5, "secret", "api-key-sk", Some("sk-[REDACTED]")),
                (6, "secret", "aws-access-key", Some("AKIA[REDACTED]")),
                (
                    7,
                    "secret",
                    "private-key",
                    Some("-----BEGIN [REDACTED] PRIVATE KEY-----")
                ),
            ]
        );

        let report = PrivacyReport {
            documents: 1,
            findings,
            ..PrivacyReport::default()
        };
        for rendered in [
            report.to_text(Paths::Redacted),
            report.to_text(Paths::Revealed),
            report.to_json(Paths::Redacted),
            report.to_json(Paths::Revealed),
        ] {
            for secret in [&ghp, &gho, &pat, &glp, &sk, &aws, &pem] {
                assert!(
                    !rendered.contains(secret.as_str()),
                    "secret leaked into output:\n{rendered}"
                );
            }
            assert!(!rendered.contains("0123456789"));
            assert!(!rendered.contains("AbCdEf"));
            assert!(!rendered.contains("RSA"));
        }
    }

    #[test]
    fn detects_emails_with_allowlist_and_skips_assets() {
        let text = "\
Owner: Alice.Smith+ops@Corp-Example.TEST
Allowed: docs@example.com
Retina image: ![logo](hero@2x.png)
Package version: crate@1.2.3
";
        let findings = scan_single(text, &["*@example.com"], &[]);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].category, PrivacyCategory::Email);
        assert_eq!(findings[0].code, "email-address");
        assert_eq!(findings[0].line, 1);
        assert_eq!(
            findings[0].redacted.as_deref(),
            Some("[REDACTED]@[REDACTED]")
        );
    }

    /// A unit of systemd made from a template, such as `user@1000.service`, is
    /// the name of a file. Only the last part of the name decides.
    #[test]
    fn a_systemd_unit_is_no_email_address() {
        let text = "\
Restart user@1000.service and getty@tty1.service.
Owner: ops@example.service.test
";
        let findings = scan_single(text, &[], &[]);
        let lines: Vec<(usize, &str)> = findings.iter().map(|f| (f.line, f.code)).collect();
        assert_eq!(lines, [(2, "email-address")]);
    }

    #[test]
    fn a_revealed_path_hides_names_that_hold_private_values() {
        let token = format!("{}{}", "ghp_", "0123456789abcdefghij0123456789ABCDEF");
        let private = [
            "jo.test@corp.test.md".to_string(),
            "mail_jo_test@corp.test_old.md".to_string(),
            "10.1.2.3.md".to_string(),
            "server_10.1.2.3_notes.md".to_string(),
            "host.10.1.2.3".to_string(),
            "box.tail0test.ts.net.md".to_string(),
            "box.tail0test.ts.net_old".to_string(),
            "C:\\Users\\jotest\\a.md".to_string(),
            format!("{token}.md"),
            format!("backup_{token}.md"),
        ];
        for name in &private {
            let shown = show_path(
                Paths::Revealed,
                &TreePath::from(format!("docs/{name}/a.md").as_str()),
            );
            assert_eq!(shown, "docs/[hidden]/a.md");
        }
        for name in [
            "docs/release-10.2.md",
            "docs/203.0.113.8.md",
            "docs/logo@2x.png",
            "docs/tests.network.md",
            "docs/home/guide/intro.md",
            "docs/@types/node.md",
            "/srv/docs",
            // A page beside the user folders is no user.
            "home/insurance.md",
        ] {
            assert_eq!(show_path(Paths::Revealed, &TreePath::from(name)), name);
        }

        let report = PrivacyReport {
            not_read: vec![Unread {
                path: TreePath::from("docs/jo.test@corp.test.md"),
                line: None,
                cause: Cause::NotUtf8,
                reason: "not UTF-8, not searched.".to_string(),
            }],
            ..PrivacyReport::default()
        };
        for text in [
            report.to_text(Paths::Revealed),
            report.to_json(Paths::Revealed),
        ] {
            assert!(text.contains("docs/[hidden].md"), "{text}");
            assert!(!text.contains("corp.test"), "{text}");
        }
    }

    #[test]
    fn a_revealed_path_hides_user_names_and_joined_addresses() {
        let mut leaks = Vec::new();
        for (before, name, after) in [
            ("/Users/", "jotest", "/docs/a.md"),
            ("/home/", "jo test+old", "/docs"),
            ("Users/", "jotest", "/a.md"),
            ("home/", "jotest", "/a.md"),
            ("backup:/Users/", "jotest", "/a.md"),
            ("C:/users/", "jotest", "/a.md"),
            ("C:\\Users/", "jotest", "/a.md"),
            ("C:/", "Users\\jotest", "/a.md"),
            ("C:\\Users/", "jotest\\docs", "/a.md"),
            ("docs/", "jo_@corp.test.md", ""),
            ("docs/", "jo_@corp.test_old.md", ""),
            ("docs/", ".jo@corp.test.md", ""),
            ("docs/", "jo@corp.test.2024", "/a.md"),
        ] {
            let path = TreePath::from(format!("{before}{name}{after}").as_str());
            let shown = show_path(Paths::Revealed, &path);
            let end = if after.is_empty() { ".md" } else { after };
            if shown != format!("{before}[hidden]{end}") {
                leaks.push(shown);
            }
        }
        assert!(leaks.is_empty(), "{leaks:#?}");
    }

    #[test]
    fn an_address_after_a_plus_or_another_sign_is_hidden() {
        let mut leaks = Vec::new();
        for name in [
            "backup+10.0.0.5",
            "backup+192.168.1.20",
            "x+jo@corp.test",
            "x+box.tail1.ts.net",
            "a=10.0.0.5",
            "(172.16.0.9)",
        ] {
            for path in [format!("docs/{name}/a.md"), format!("docs/{name}.md")] {
                let shown = show_path(Paths::Revealed, &TreePath::from(path.as_str()));
                if shown.contains(name) {
                    leaks.push(shown);
                }
            }
            if private_kind(name).is_none() {
                leaks.push(name.to_string());
            }
        }
        assert!(leaks.is_empty(), "{leaks:#?}");
    }

    #[test]
    fn json_and_text_reports_are_canonical_and_hide_paths_when_asked() {
        let report = PrivacyReport {
            documents: 2,
            findings: vec![PrivacyFinding::content(
                TreePath::from("docs/secret.md"),
                4,
                9,
                PrivacyCategory::Secret,
                "aws-access-key",
                "AKIA[REDACTED]",
            )],
            settings: Some(CONFIG_FILE.to_string()),
            ..PrivacyReport::default()
        };
        let raw = report.to_json(Paths::Redacted);
        let parsed: Value = serde_json::from_str(&raw).unwrap();
        let mut canonical = serde_json::to_string_pretty(&parsed).unwrap();
        canonical.push('\n');
        assert_eq!(raw, canonical);
        assert_eq!(parsed["schema"], PRIVACY_SCHEMA);
        assert_eq!(parsed["paths"], "hidden");
        assert_eq!(parsed["summary"]["documents"], 2);
        assert_eq!(parsed["summary"]["findings"], 1);
        assert_eq!(parsed["summary"]["by_category"]["secret"], 1);
        assert!(!raw.contains("docs/secret.md"));
        assert!(parsed["findings"][0]["path"]
            .as_str()
            .unwrap()
            .starts_with("path#"));

        let revealed = report.to_json(Paths::Revealed);
        assert!(revealed.contains("docs/secret.md"));

        let text = report.to_text(Paths::Revealed);
        assert_eq!(
            text,
            "2 documents read, 1 finding. Not read: 0 files that are not Markdown.\n\
             Only the files as they are now were read. Older versions in Git were not searched.\n\
             stops   docs/secret.md:4: secret (aws-access-key), value hidden. Remove it, or \
             allow it under privacy in lore.yaml.\n"
        );
    }

    #[test]
    fn detects_all_six_github_token_kinds() {
        let tokens = [
            (
                "classic personal",
                "ghp_",
                "0123456789abcdefghij0123456789ABCDEF",
            ),
            (
                "fine-grained personal",
                "github_pat_",
                "11AAAAAA00000000000000_bbbbbbbbbbbb",
            ),
            ("OAuth app", "gho_", "zyxwvutsrqponmlkjihg9876543210FEDCBA"),
            (
                "user of GitHub App",
                "ghu_",
                "abcde12345FGHIJ67890klmno12345PQRSTU",
            ),
            (
                "installation of GitHub App",
                "ghs_",
                "12345abcde67890FGHIJ12345klmno67890P",
            ),
            ("refresh", "ghr_", "98765zyxwv43210utsrq98765ponml43210K"),
        ];
        for (label, prefix, body) in tokens {
            let token = format!("{prefix}{body}");
            let findings = scan_single(&format!("token: {token}\n"), &[], &[]);
            assert_eq!(findings.len(), 1, "{label}");
            assert_eq!(findings[0].category, PrivacyCategory::Secret, "{label}");
            assert_eq!(findings[0].code, "github-token", "{label}");
            let redacted = findings[0].redacted.as_deref().unwrap_or("");
            assert_eq!(redacted, format!("{prefix}[REDACTED]"), "{label}");
            assert!(!redacted.contains(body), "{label} leaked secret");
        }
    }

    #[test]
    fn github_noreply_bot_in_adjacent_table_cell_does_not_exempt_real_address() {
        for (row, expected_masked) in [
            ("[bot]jo@users.noreply.github.com", "[bot][hidden]"),
            ("[bot] jo@users.noreply.github.com", "[bot] [hidden]"),
            (
                "|x[bot]@users.noreply.github.com|jo@users.noreply.github.com|",
                "|x[bot]@users.noreply.github.com|[hidden]|",
            ),
            ("a[bot],jo@users.noreply.github.com", "a[bot],[hidden]"),
        ] {
            let findings = scan_single(&format!("{row}\n"), &[], &[]);
            assert_eq!(findings.len(), 1, "{row}: {findings:?}");
            assert_eq!(findings[0].category, PrivacyCategory::Email, "{row}");
            assert_eq!(findings[0].code, "email-address", "{row}");
            let masked = conceal(row, &[]);
            assert_eq!(masked, expected_masked, "{row}");
        }

        for exempt in [
            "12345+name[bot]@users.noreply.github.com",
            "name[BOT]@users.noreply.github.com",
            "$USER@users.noreply.github.com",
        ] {
            let findings = scan_single(&format!("{exempt}\n"), &[], &[]);
            assert!(findings.is_empty(), "{exempt}: {findings:?}");
            assert_eq!(conceal(exempt, &[]), exempt, "{exempt}");
        }
    }

    #[test]
    fn rfc_specification_cidr_blocks_are_exempt_while_hosts_and_subnets_still_stop() {
        for spec_block in [
            "10.0.0.0/8",
            "RFC 1918 defines 10.0.0.0/8, 172.16.0.0/12, and 192.168.0.0/16.",
            "RFC 6598 defines CGNAT `100.64.0.0/10`.",
            "Ranges: \"10.0.0.0/8\" '172.16.0.0/12' (192.168.0.0/16) [100.64.0.0/10] <10.0.0.0/8>; 172.16.0.0/12: 192.168.0.0/16. Next",
            "Typographic quotes: \u{201C}10.0.0.0/8\u{201D}, \u{2018}172.16.0.0/12\u{2019}, \u{201C}192.168.0.0/16.\u{201D} \u{2018}100.64.0.0/10.\u{2019}",
            "|10.0.0.0/8|172.16.0.0/12|192.168.0.0/16|100.64.0.0/10|",
        ] {
            let findings = scan_single(spec_block, &[], &[]);
            assert!(findings.is_empty(), "{spec_block}: {findings:?}");
        }
        // Bare network bases, narrower subnets, non-allowlisted neighbors
        // before or after (including non-ASCII letters, hyphen, slash, equals,
        // or a non-sentence dot), and host IPs must all remain findings.
        for must_stop in [
            "10.0.0.0",
            "172.16.0.0",
            "192.168.0.0",
            "100.64.0.0",
            "10.0.0.0/24",
            "172.16.0.0/16",
            "192.168.0.0/24",
            "100.64.0.0/16",
            "10.0.0.0/80",
            "10.0.0.0/8prod",
            "10.0.0.0/8_a",
            "10.0.0.0/8-a",
            "10.0.0.0/8/x",
            "10.0.0.0/8ä",
            "ä10.0.0.0/8",
            "-10.0.0.0/8",
            "/10.0.0.0/8",
            "net=10.0.0.0/8",
            "10.0.0.0/8=prod",
            "10.0.0.0/8.com",
            "10.0.0.0/8.0",
            "-172.16.0.0/12",
            "172.16.0.0/12ä",
            "-192.168.0.0/16",
            "100.64.0.0/10net",
            "100.64.0.0/10ü",
            "10.0.0.1",
            "172.16.4.2",
            "192.168.1.1",
            "100.64.0.1",
        ] {
            let findings = scan_single(&format!("addr {must_stop}\n"), &[], &[]);
            assert_eq!(findings.len(), 1, "{must_stop}: {findings:?}");
        }
    }
}
