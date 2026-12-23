//! Read-only privacy and secret scanner (`lore privacy`, `lore-privacy/v1`).
//!
//! Scans in-scope Markdown documents for private network literals (Tailscale
//! `*.ts.net`, CGNAT `100.64.0.0/10`, RFC 1918 IPv4), local workstation home
//! paths (`/Users/<name>/`, `/home/<name>/`, `C:\Users\<name>\`), common
//! secret/token prefixes and PEM private key headers, and email addresses.
//!
//! Matched sensitive values are always redacted in both text and JSON reports
//! so `lore privacy` never echoes raw secrets or personal data. Like the rest
//! of `lore-core`, this module never writes files, opens network connections
//! or spawns processes.

use std::fmt::Write as _;
use std::fs;
use std::path::Path;

use serde_json::{json, Map, Value};

use crate::config::{Config, DEFAULT_MAX_FILE_BYTES};
use crate::glob::{Glob, GlobError};
use crate::index::is_symlink_path;
use crate::report::{redact_bytes, Paths, TreePath};
use crate::{walk, InputError};

/// The privacy report schema identifier.
pub const PRIVACY_SCHEMA: &str = "lore-privacy/v1";

/// Which privacy category produced a finding. Order here is report order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PrivacyCategory {
    /// A file or directory that could not be scanned.
    Input,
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
    pub const ALL: [PrivacyCategory; 5] = [
        PrivacyCategory::Input,
        PrivacyCategory::Network,
        PrivacyCategory::Path,
        PrivacyCategory::Secret,
        PrivacyCategory::Email,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            PrivacyCategory::Input => "input",
            PrivacyCategory::Network => "network",
            PrivacyCategory::Path => "path",
            PrivacyCategory::Secret => "secret",
            PrivacyCategory::Email => "email",
        }
    }
}

/// One privacy finding in one file.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct PrivacyFinding {
    /// The tree-relative path of the file.
    pub path: TreePath,
    /// 1-based line number when the finding comes from file content.
    pub line: Option<usize>,
    /// 1-based character column when the finding comes from file content.
    pub column: Option<usize>,
    pub category: PrivacyCategory,
    pub code: &'static str,
    /// Redacted snippet that never contains the raw secret or personal value.
    pub redacted: Option<String>,
}

impl PrivacyFinding {
    pub fn input(code: &'static str, path: impl Into<TreePath>) -> Self {
        PrivacyFinding {
            path: path.into(),
            line: None,
            column: None,
            category: PrivacyCategory::Input,
            code,
            redacted: None,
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
            line: Some(line),
            column: Some(column),
            category,
            code,
            redacted: Some(redacted.into()),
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

/// Extra runtime allowlists merged with any `privacy` block in `lore.json`.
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
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrivacyReport {
    /// Number of in-scope files scanned.
    pub files: usize,
    /// Sorted by path, line, column, category, code and redacted snippet.
    pub findings: Vec<PrivacyFinding>,
}

impl PrivacyReport {
    pub fn is_clean(&self) -> bool {
        self.findings.is_empty()
    }

    fn count(&self, category: PrivacyCategory) -> usize {
        self.findings
            .iter()
            .filter(|f| f.category == category)
            .count()
    }

    /// The canonical `lore-privacy/v1` JSON report: sorted keys, two-space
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
                if let Some(line) = f.line {
                    object.insert("line".into(), json!(line));
                }
                object.insert("path".into(), json!(show_path(paths, &f.path)));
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

        let paths_mode = match paths {
            Paths::Redacted => "redacted",
            Paths::Revealed => "revealed",
        };
        let report = json!({
            "schema": PRIVACY_SCHEMA,
            "paths": paths_mode,
            "summary": {
                "files": self.files,
                "findings": self.findings.len(),
                "by_category": by_category,
            },
            "findings": findings,
        });
        let mut out =
            serde_json::to_string_pretty(&report).expect("a JSON value always serializes");
        out.push('\n');
        out
    }

    /// A short human summary, one line per finding, with matched values always
    /// redacted and paths redacted unless `Paths::Revealed`.
    pub fn to_text(&self, paths: Paths) -> String {
        let mut out = String::new();
        let _ = writeln!(
            out,
            "lore privacy: {} finding{} in {} file{}",
            self.findings.len(),
            plural(self.findings.len()),
            self.files,
            plural(self.files),
        );
        let counts: Vec<String> = PrivacyCategory::ALL
            .iter()
            .map(|&c| format!("{} {}", c.as_str(), self.count(c)))
            .collect();
        let _ = writeln!(out, "{}", counts.join(", "));
        for f in &self.findings {
            let shown_path = show_path(paths, &f.path);
            let location = match (f.line, f.column) {
                (Some(line), Some(col)) => format!("{shown_path}:{line}:{col}"),
                (Some(line), None) => format!("{shown_path}:{line}"),
                _ => shown_path,
            };
            let _ = write!(out, "{location} {}/{}", f.category.as_str(), f.code);
            if let Some(redacted) = &f.redacted {
                let _ = write!(out, " redacted={redacted}");
            }
            out.push('\n');
        }
        out
    }
}

/// Runs the read-only privacy scanner on the tree at `root`.
///
/// When `config` is provided, in-scope files follow `config.types`,
/// `config.exclude`, `config.max_file_bytes` and `config.privacy`. When
/// `config` is `None`, all `.md` and `.markdown` files under `root` are
/// scanned with [`DEFAULT_MAX_FILE_BYTES`]. Symbolic links are never followed,
/// a `root` that is one is refused, and `.git` directories are skipped.
pub fn scan(
    root: &Path,
    config: Option<&Config>,
    extra: &PrivacyOptions,
) -> Result<PrivacyReport, InputError> {
    if is_symlink_path(root) {
        return Err(InputError("the tree is a symbolic link".to_string()));
    }
    let root = fs::canonicalize(root)
        .map_err(|e| InputError(format!("cannot open the tree: {}", e.kind())))?;
    if !root.is_dir() {
        return Err(InputError("the tree is not a directory".to_string()));
    }

    let max_file_bytes = config.map_or(DEFAULT_MAX_FILE_BYTES, |c| c.max_file_bytes);
    let allow_emails: Vec<&Glob> = config
        .into_iter()
        .flat_map(|c| c.privacy.allow_emails.iter())
        .chain(extra.allow_emails.iter())
        .collect();
    let allow_private_ips: Vec<&IpAllowRule> = config
        .into_iter()
        .flat_map(|c| c.privacy.allow_private_ips.iter())
        .chain(extra.allow_private_ips.iter())
        .collect();
    let allow_paths: Vec<&Glob> = config
        .into_iter()
        .flat_map(|c| c.privacy.allow_paths.iter())
        .chain(extra.allow_paths.iter())
        .collect();

    let tree = walk::walk(&root);
    let mut findings = Vec::new();
    for (dir, _reason) in &tree.unreadable {
        findings.push(PrivacyFinding::input("unreadable-directory", dir.clone()));
    }

    let mut files_scanned = 0usize;
    for file in &tree.files {
        let display = file.path.display();
        let in_scope = match config {
            Some(cfg) => cfg.type_of(&display).is_some(),
            None => is_markdown_path(&file.path),
        };
        if !in_scope || allow_paths.iter().any(|g| g.is_match(&display)) {
            continue;
        }
        files_scanned += 1;

        match fs::metadata(&file.full) {
            Ok(meta) if meta.len() > max_file_bytes => {
                findings.push(PrivacyFinding::input("file-too-large", file.path.clone()));
                continue;
            }
            Ok(_) => {}
            Err(_) => {
                findings.push(PrivacyFinding::input("unreadable-file", file.path.clone()));
                continue;
            }
        }
        let Ok(bytes) = fs::read(&file.full) else {
            findings.push(PrivacyFinding::input("unreadable-file", file.path.clone()));
            continue;
        };
        let Ok(text) = std::str::from_utf8(&bytes) else {
            findings.push(PrivacyFinding::input("not-utf8", file.path.clone()));
            continue;
        };
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        scan_text(
            &file.path,
            text,
            &allow_emails,
            &allow_private_ips,
            &mut findings,
        );
    }

    findings.sort();
    Ok(PrivacyReport {
        files: files_scanned,
        findings,
    })
}

fn is_markdown_path(path: &TreePath) -> bool {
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

fn scan_text(
    path: &TreePath,
    text: &str,
    allow_emails: &[&Glob],
    allow_private_ips: &[&IpAllowRule],
    out: &mut Vec<PrivacyFinding>,
) {
    for (idx, raw_line) in text.split('\n').enumerate() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if line.is_empty() {
            continue;
        }
        let line_no = idx + 1;
        let mut matches = Vec::new();
        scan_secrets(line, &mut matches);
        scan_tailscale(line, &mut matches);
        scan_private_ips(line, allow_private_ips, &mut matches);
        scan_home_paths(line, &mut matches);
        scan_emails(line, allow_emails, &mut matches);

        for m in matches {
            let col = line[..m.start].chars().count() + 1;
            out.push(PrivacyFinding::content(
                path.clone(),
                line_no,
                col,
                m.category,
                m.code,
                m.redacted,
            ));
        }
    }
}

fn overlaps_any(matches: &[LineMatch], start: usize, end: usize) -> bool {
    matches.iter().any(|m| start < m.end && m.start < end)
}

// ---------------------------------------------------------------------------
// Secrets & private keys
// ---------------------------------------------------------------------------

fn scan_secrets(line: &str, out: &mut Vec<LineMatch>) {
    let bytes = line.as_bytes();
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
                if let Some((prefix, code, end)) = match_git_token(bytes, i) {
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
            b's' => {
                if let Some(end) = match_sk_token(bytes, i) {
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
            }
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

fn match_git_token(bytes: &[u8], i: usize) -> Option<(&'static str, &'static str, usize)> {
    if i > 0 && is_ident_char(bytes[i - 1]) {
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
        if i > 0 && bytes[i - 1] == b'-' {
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

fn match_sk_token(bytes: &[u8], i: usize) -> Option<usize> {
    if i > 0 && (is_ident_char(bytes[i - 1]) || bytes[i - 1] == b'-') {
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
        return None;
    }
    // Avoid hyphenated lowercase English slugs while catching all real and
    // synthetic API keys (which contain digits, uppercase, or a long unbroken
    // alphanumeric segment).
    let has_digit = tail.iter().any(u8::is_ascii_digit);
    let has_upper = tail.iter().any(u8::is_ascii_uppercase);
    let max_alnum_run = longest_run(tail, u8::is_ascii_alphanumeric);
    if has_digit || has_upper || max_alnum_run >= 16 {
        Some(end)
    } else {
        None
    }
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

fn scan_tailscale(line: &str, out: &mut Vec<LineMatch>) {
    let bytes = line.as_bytes();
    if bytes.len() < 8 {
        return;
    }
    let mut i = 0;
    while i + 7 <= bytes.len() {
        if bytes[i] == b'.' && bytes[i + 1..i + 7].eq_ignore_ascii_case(b"ts.net") {
            let end = i + 7;
            // After `.ts.net`, reject if immediately followed by a DNS label
            // character or `.` + DNS label char (e.g. `foo.ts.net.example.com`).
            let trailing_ok = match bytes.get(end) {
                None => true,
                Some(&b'.') => !bytes.get(end + 1).is_some_and(|&c| is_dns_char(c)),
                Some(&c) => !is_dns_char(c) && c != b'_',
            };
            if trailing_ok {
                // Walk left to capture DNS labels before `.ts.net`.
                let mut start = i;
                while start > 0 && (is_dns_char(bytes[start - 1]) || bytes[start - 1] == b'.') {
                    start -= 1;
                }
                while start < i && bytes[start] == b'.' {
                    start += 1;
                }
                let leading_ok = start == 0 || !is_ident_char(bytes[start - 1]);
                let prefix = &bytes[start..i];
                if leading_ok && valid_dns_prefix(prefix) && !overlaps_any(out, start, end) {
                    out.push(LineMatch {
                        start,
                        end,
                        category: PrivacyCategory::Network,
                        code: "tailscale-host",
                        redacted: "[REDACTED].ts.net".to_string(),
                    });
                    i = end;
                    continue;
                }
            }
        }
        i += 1;
    }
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

fn scan_private_ips(line: &str, allow_private_ips: &[&IpAllowRule], out: &mut Vec<LineMatch>) {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        // Every RFC 1918 (10/8, 172.16/12, 192.168/16) and CGNAT (100.64/10)
        // IPv4 literal starts with ASCII `'1'`.
        if bytes[i] == b'1' && (i == 0 || !is_ip_left_neighbor(bytes[i - 1])) {
            if let Some((ip, end)) = parse_ipv4_at(bytes, i) {
                let right_ok = match bytes.get(end) {
                    None => true,
                    Some(&b'.') => !bytes.get(end + 1).is_some_and(u8::is_ascii_alphanumeric),
                    Some(&c) => !c.is_ascii_alphanumeric() && c != b'_',
                };
                if right_ok {
                    let classified = classify_private_ip(ip);
                    if let Some((code, redacted)) = classified {
                        let ip_text = &line[i..end];
                        let allowed = allow_private_ips.iter().any(|r| r.matches(ip, ip_text));
                        if !allowed && !overlaps_any(out, i, end) {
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
            }
        }
        i += 1;
    }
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

fn scan_home_paths(line: &str, out: &mut Vec<LineMatch>) {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'/' && (i == 0 || !is_path_left_neighbor(bytes[i - 1])) {
            if let Some((code, redacted, end)) = match_unix_home(line, i) {
                if !overlaps_any(out, i, end) {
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
            }
        } else if bytes[i].is_ascii_alphabetic()
            && bytes.get(i + 1) == Some(&b':')
            && (i == 0 || !is_path_left_neighbor(bytes[i - 1]))
        {
            if let Some(end) = match_windows_home(line, i) {
                if !overlaps_any(out, i, end) {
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
        }
        i += 1;
    }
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

fn scan_emails(line: &str, allow_emails: &[&Glob], out: &mut Vec<LineMatch>) {
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'@' {
            if let Some((start, end)) = match_email_around(bytes, i) {
                let candidate = &line[start..end];
                let lower = candidate.to_ascii_lowercase();
                let domain = &lower[i - start + 1..];
                // Skip Tailscale hosts (`ssh user@box.ts.net`, already reported
                // as `network/tailscale-host`) and retina asset filenames
                // (`icon@2x.png`).
                if !domain.ends_with(".ts.net")
                    && !is_retina_asset(domain)
                    && !overlaps_any(out, start, end)
                    && !allow_emails.iter().any(|g| g.is_match(&lower))
                {
                    out.push(LineMatch {
                        start,
                        end,
                        category: PrivacyCategory::Email,
                        code: "email-address",
                        redacted: "[REDACTED]@[REDACTED]".to_string(),
                    });
                    i = end;
                    continue;
                }
            }
        }
        i += 1;
    }
}

fn match_email_around(bytes: &[u8], at: usize) -> Option<(usize, usize)> {
    // Local part to the left of `@`.
    let mut start = at;
    while start > 0 && is_email_local_char(bytes[start - 1]) {
        start -= 1;
    }
    let local = &bytes[start..at];
    if local.is_empty()
        || local.len() > 64
        || local[0] == b'.'
        || local[local.len() - 1] == b'.'
        || local.windows(2).any(|w| w == b"..")
    {
        return None;
    }

    // Domain part to the right of `@`.
    let mut end = at + 1;
    while end < bytes.len() && (is_dns_char(bytes[end]) || bytes[end] == b'.') {
        end += 1;
    }
    // Trim trailing sentence punctuation `.` (e.g. `Mail a@example.com.`).
    while end > at + 1 && bytes[end - 1] == b'.' {
        end -= 1;
    }
    let domain = &bytes[at + 1..end];
    if domain.is_empty() || domain.len() > 253 {
        return None;
    }
    let labels: Vec<&[u8]> = domain.split(|&b| b == b'.').collect();
    if labels.len() < 2 {
        return None;
    }
    for label in &labels {
        if label.is_empty() || label.len() > 63 {
            return None;
        }
        if label[0] == b'-' || label[label.len() - 1] == b'-' {
            return None;
        }
    }
    let tld = labels[labels.len() - 1];
    if tld.len() < 2 || tld.len() > 24 || !tld.iter().all(u8::is_ascii_alphabetic) {
        return None;
    }
    // Reject if followed immediately by an identifier character (e.g. `a@example.com_x`).
    if bytes
        .get(end)
        .is_some_and(|&c| c.is_ascii_alphanumeric() || c == b'_')
    {
        return None;
    }
    Some((start, end))
}

fn is_email_local_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'%' | b'+' | b'-')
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

/// How an error names a path the user passed to `lore privacy`.
pub fn show_native_path(paths: Paths, path: &Path) -> String {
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
    word.contains(['/', '\\']) || holds_private_value(word)
}

/// A revealed path still hides the user name of a home path, and each file or
/// folder name that holds a private value.
fn show_path(paths: Paths, path: &TreePath) -> String {
    if paths == Paths::Redacted {
        return redact_bytes(path.as_bytes());
    }
    let names: Vec<&[u8]> = path.as_bytes().split(|&b| b == b'/').collect();
    let mut shown = Vec::with_capacity(names.len());
    for (i, &name) in names.iter().enumerate() {
        let text = TreePath::from_bytes(name.to_vec()).display().into_owned();
        // A Windows path may mix both separators, so its user name may stand
        // in this name and its drive in an earlier one.
        let so_far = String::from_utf8_lossy(&names[..=i].join(&b'\\')).into_owned();
        let mut homes = Vec::new();
        scan_home_paths(&so_far, &mut homes);
        let start = so_far.len() - String::from_utf8_lossy(name).len();
        let ends_here = homes.iter().any(|home| home.end > start);
        if ends_here || is_home_user(&names[..i], name) || holds_private_value(&text) {
            shown.push(redact_bytes(name));
        } else {
            shown.push(text);
        }
    }
    shown.join("/")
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

/// Whether a file or folder name holds a value the scan looks for. Names join
/// words with `_`, `-` and `.`, so a value may start or end at any of them,
/// where running text would not count it.
fn holds_private_value(name: &str) -> bool {
    let bytes = name.as_bytes();
    // `_` is one byte, as is the space, so offsets stay the same.
    let spaced = name.replace('_', " ");
    let lower = spaced.to_ascii_lowercase();
    let mut found = Vec::new();
    scan_home_paths(name, &mut found);
    scan_emails(name, &[], &mut found);
    scan_emails(&spaced, &[], &mut found);
    !found.is_empty()
        || holds_joined_address(name, &spaced)
        || lower.match_indices(".ts.net").any(|(i, host)| {
            let next = lower.as_bytes().get(i + host.len());
            i > 0 && is_dns_char(lower.as_bytes()[i - 1]) && !next.is_some_and(|&b| is_dns_char(b))
        })
        || (0..bytes.len())
            .filter(|&i| i == 0 || matches!(bytes[i - 1], b'_' | b'-' | b'.' | b' '))
            .any(|i| {
                scan_secrets(&name[i..], &mut found);
                let ip = parse_ipv4_at(bytes, i);
                !found.is_empty() || ip.is_some_and(|(ip, _)| classify_private_ip(ip).is_some())
            })
}

/// Finds an address that running text would not count: its first part ends in
/// `_` or starts with `.`, or its domain goes on as `_old` or `.2024`.
/// `spaced` is `name` with each `_` as a space.
fn holds_joined_address(name: &str, spaced: &str) -> bool {
    name.match_indices('@').any(|(at, _)| {
        let before = at.checked_sub(1).map(|i| name.as_bytes()[i]);
        let domain = &spaced[at..];
        let ends = domain.match_indices('.').map(|(end, _)| end);
        before.is_some_and(|b| is_email_local_char(b) || !b.is_ascii())
            && ends.chain([domain.len()]).any(|end| {
                let mut found = Vec::new();
                scan_emails(&format!("x{}", &domain[..end]), &[], &mut found);
                !found.is_empty()
            })
    })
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
        let email_globs: Vec<Glob> = allow_emails
            .iter()
            .map(|p| PrivacyOptions::parse_email_pattern(p).unwrap())
            .collect();
        let email_refs: Vec<&Glob> = email_globs.iter().collect();
        let ip_rules: Vec<IpAllowRule> = allow_ips
            .iter()
            .map(|p| PrivacyOptions::parse_ip_rule(p).unwrap())
            .collect();
        let ip_refs: Vec<&IpAllowRule> = ip_rules.iter().collect();

        let mut findings = Vec::new();
        scan_text(
            &TreePath::from("doc.md"),
            text,
            &email_refs,
            &ip_refs,
            &mut findings,
        );
        findings.sort();
        findings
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
            .map(|f| (f.line.unwrap(), f.code, f.redacted.as_deref()))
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
            .map(|f| (f.line.unwrap(), f.code, f.redacted.as_deref()))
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
        let codes: Vec<(usize, &str)> =
            findings.iter().map(|f| (f.line.unwrap(), f.code)).collect();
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
            .map(|f| {
                (
                    f.line.unwrap(),
                    f.category.as_str(),
                    f.code,
                    f.redacted.as_deref(),
                )
            })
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

        let report = PrivacyReport { files: 1, findings };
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
        assert_eq!(findings[0].line, Some(1));
        assert_eq!(
            findings[0].redacted.as_deref(),
            Some("[REDACTED]@[REDACTED]")
        );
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
            let hidden = redact_bytes(name.as_bytes());
            let shown = show_path(
                Paths::Revealed,
                &TreePath::from(format!("docs/{name}/a.md").as_str()),
            );
            assert_eq!(shown, format!("docs/{hidden}/a.md"));
        }
        for name in [
            "docs/release-10.2.md",
            "docs/203.0.113.8.md",
            "docs/logo@2x.png",
            "docs/tests.network.md",
            "docs/home/guide/intro.md",
            "docs/@types/node.md",
            "/srv/docs",
        ] {
            assert_eq!(show_path(Paths::Revealed, &TreePath::from(name)), name);
        }

        let report = PrivacyReport {
            files: 1,
            findings: vec![PrivacyFinding::input(
                "not-utf8",
                TreePath::from("docs/jo.test@corp.test.md"),
            )],
        };
        for text in [
            report.to_text(Paths::Revealed),
            report.to_json(Paths::Revealed),
        ] {
            assert!(text.contains("docs/path#"), "{text}");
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
            let hidden = redact_bytes(name.as_bytes());
            if shown != format!("{before}{hidden}{after}") {
                leaks.push(shown);
            }
        }
        assert!(leaks.is_empty(), "{leaks:#?}");
    }

    #[test]
    fn json_and_text_reports_are_canonical_and_redact_paths_by_default() {
        let report = PrivacyReport {
            files: 2,
            findings: vec![PrivacyFinding::content(
                TreePath::from("docs/secret.md"),
                4,
                9,
                PrivacyCategory::Secret,
                "aws-access-key",
                "AKIA[REDACTED]",
            )],
        };
        let raw = report.to_json(Paths::Redacted);
        let parsed: Value = serde_json::from_str(&raw).unwrap();
        let mut canonical = serde_json::to_string_pretty(&parsed).unwrap();
        canonical.push('\n');
        assert_eq!(raw, canonical);
        assert_eq!(parsed["schema"], PRIVACY_SCHEMA);
        assert_eq!(parsed["paths"], "redacted");
        assert_eq!(parsed["summary"]["files"], 2);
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
            "lore privacy: 1 finding in 2 files\ninput 0, network 0, path 0, secret 1, email 0\ndocs/secret.md:4:9 secret/aws-access-key redacted=AKIA[REDACTED]\n"
        );
    }
}
