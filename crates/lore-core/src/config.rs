//! The `lore.json` configuration.

use std::fmt;

use serde_json::{Map, Value};

use crate::glob::{Glob, GlobError, Show};
use crate::privacy::{may_be_private, IpAllowRule, PrivacyOptions};

/// The file name lore reads at the tree root.
pub const CONFIG_FILE: &str = "lore.json";

/// Files larger than this are reported and not read, unless configured.
pub const DEFAULT_MAX_FILE_BYTES: u64 = 16 * 1024 * 1024;

/// One document type: which files it covers and how long they stay fresh.
#[derive(Clone, Debug)]
pub struct DocType {
    pub name: String,
    pub include: Vec<Glob>,
    pub max_age_days: u32,
}

/// Optional privacy scanner allowlists configured in `lore.json`.
#[derive(Clone, Debug, Default)]
pub struct PrivacyConfig {
    pub allow_emails: Vec<Glob>,
    pub allow_private_ips: Vec<IpAllowRule>,
    pub allow_paths: Vec<Glob>,
}

/// The parsed and validated configuration.
#[derive(Clone, Debug)]
pub struct Config {
    /// Ordered; the first type whose `include` matches a file wins.
    pub types: Vec<DocType>,
    /// Applied before any type.
    pub exclude: Vec<Glob>,
    pub required: Vec<String>,
    pub entry_points: Vec<Glob>,
    pub exempt_status: Vec<String>,
    pub max_file_bytes: u64,
    pub privacy: PrivacyConfig,
}

/// A configuration the tool cannot use.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConfigError(pub String);

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ConfigError {}

fn err<T>(message: impl Into<String>) -> Result<T, ConfigError> {
    Err(ConfigError(message.into()))
}

const TOP_KEYS: &[&str] = &[
    "types",
    "exclude",
    "required",
    "entry_points",
    "exempt_status",
    "max_file_bytes",
    "privacy",
];
const TYPE_KEYS: &[&str] = &["name", "include", "max_age_days"];
const PRIVACY_KEYS: &[&str] = &["allow_emails", "allow_private_ips", "allow_paths"];

impl Config {
    /// Parses and validates the text of a `lore.json` file.
    pub fn parse(text: &str) -> Result<Config, ConfigError> {
        Config::parse_as(text, &str::to_string)
    }

    /// [`Config::parse`], with errors that give patterns, and names that may
    /// be paths, as `show` does.
    pub fn parse_as(text: &str, show: Show) -> Result<Config, ConfigError> {
        let value: Value = match serde_json::from_str(text) {
            Ok(value) => value,
            Err(e) => return err(format!("config is not valid JSON: {e}")),
        };
        let Value::Object(top) = value else {
            return err("config must be a JSON object");
        };
        reject_unknown(&top, TOP_KEYS, "config", show)?;

        let Some(types_value) = top.get("types") else {
            return err("config is missing `types`");
        };
        let Value::Array(type_items) = types_value else {
            return err("`types` must be an array");
        };
        let mut types: Vec<DocType> = Vec::with_capacity(type_items.len());
        for (index, item) in type_items.iter().enumerate() {
            let where_ = format!("types[{index}]");
            let Value::Object(object) = item else {
                return err(format!("`{where_}` must be an object"));
            };
            reject_unknown(object, TYPE_KEYS, &where_, show)?;
            let name = match object.get("name") {
                Some(Value::String(s)) if !s.trim().is_empty() => s.clone(),
                Some(_) => return err(format!("`{where_}.name` must be a non-empty string")),
                None => return err(format!("`{where_}` is missing `name`")),
            };
            if types.iter().any(|t| t.name == name) {
                let name = show_name(&name, show);
                return err(format!("type name `{name}` is used twice"));
            }
            let include = match object.get("include") {
                Some(value) => globs(value, &format!("{where_}.include"), show)?,
                None => return err(format!("`{where_}` is missing `include`")),
            };
            if include.is_empty() {
                return err(format!("`{where_}.include` must list at least one glob"));
            }
            let max_age_days = match object.get("max_age_days") {
                Some(Value::Number(n)) => match n.as_u64().and_then(|v| u32::try_from(v).ok()) {
                    Some(v) => v,
                    None => {
                        return err(format!(
                            "`{where_}.max_age_days` must be a whole number from 0 to {}",
                            u32::MAX
                        ))
                    }
                },
                Some(_) => return err(format!("`{where_}.max_age_days` must be a number")),
                None => return err(format!("`{where_}` is missing `max_age_days`")),
            };
            types.push(DocType {
                name,
                include,
                max_age_days,
            });
        }

        let exclude = match top.get("exclude") {
            Some(value) => globs(value, "exclude", show)?,
            None => Vec::new(),
        };
        let required = match top.get("required") {
            Some(value) => strings(value, "required")?,
            None => ["owner", "status", "source", "last_reviewed"]
                .iter()
                .map(|s| s.to_string())
                .collect(),
        };
        let entry_points = match top.get("entry_points") {
            Some(value) => globs(value, "entry_points", show)?,
            None => vec![
                Glob::new("README.md").expect("valid default"),
                Glob::new("index.md").expect("valid default"),
            ],
        };
        let exempt_status = match top.get("exempt_status") {
            Some(value) => strings(value, "exempt_status")?,
            None => vec!["archived".to_string(), "superseded".to_string()],
        };
        let max_file_bytes = match top.get("max_file_bytes") {
            Some(Value::Number(n)) => match n.as_u64() {
                Some(v) if v > 0 => v,
                _ => return err("`max_file_bytes` must be a whole number above 0"),
            },
            Some(_) => return err("`max_file_bytes` must be a number"),
            None => DEFAULT_MAX_FILE_BYTES,
        };
        let privacy = match top.get("privacy") {
            Some(value) => parse_privacy(value, show)?,
            None => PrivacyConfig::default(),
        };

        Ok(Config {
            types,
            exclude,
            required,
            entry_points,
            exempt_status,
            max_file_bytes,
            privacy,
        })
    }

    /// The index of the type that owns `path`, or `None` when the file is
    /// excluded or matches no type (out of scope).
    pub fn type_of(&self, path: &str) -> Option<usize> {
        if self.exclude.iter().any(|g| g.is_match(path)) {
            return None;
        }
        self.types
            .iter()
            .position(|t| t.include.iter().any(|g| g.is_match(path)))
    }

    /// True when `path` is excluded.
    pub fn is_excluded(&self, path: &str) -> bool {
        self.exclude.iter().any(|g| g.is_match(path))
    }

    /// True when `path` may have no inbound link.
    pub fn is_entry_point(&self, path: &str) -> bool {
        self.entry_points.iter().any(|g| g.is_match(path))
    }
}

/// A key or type name in an error: as written, unless it may be private.
fn show_name(name: &str, show: Show) -> String {
    if may_be_private(name) {
        show(name)
    } else {
        name.to_string()
    }
}

fn reject_unknown(
    object: &Map<String, Value>,
    allowed: &[&str],
    where_: &str,
    show: Show,
) -> Result<(), ConfigError> {
    // serde_json's map is ordered, so the first unknown key is deterministic.
    for key in object.keys() {
        if !allowed.contains(&key.as_str()) {
            return err(format!(
                "unknown key `{}` in {where_}; allowed: {}",
                show_name(key, show),
                allowed.join(", ")
            ));
        }
    }
    Ok(())
}

fn strings(value: &Value, where_: &str) -> Result<Vec<String>, ConfigError> {
    let Value::Array(items) = value else {
        return err(format!("`{where_}` must be an array of strings"));
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        match item {
            Value::String(s) if !s.is_empty() => out.push(s.clone()),
            _ => return err(format!("`{where_}` must contain only non-empty strings")),
        }
    }
    Ok(out)
}

fn globs(value: &Value, where_: &str, show: Show) -> Result<Vec<Glob>, ConfigError> {
    patterns(value, where_, show, Glob::new)
}

fn patterns<T>(
    value: &Value,
    where_: &str,
    show: Show,
    compile: impl Fn(&str) -> Result<T, GlobError>,
) -> Result<Vec<T>, ConfigError> {
    strings(value, where_)?
        .iter()
        .map(|s| compile(s).map_err(|e| ConfigError(format!("`{where_}`: {}", e.message(show)))))
        .collect()
}

fn parse_privacy(value: &Value, show: Show) -> Result<PrivacyConfig, ConfigError> {
    let Value::Object(object) = value else {
        return err("`privacy` must be an object");
    };
    reject_unknown(object, PRIVACY_KEYS, "privacy", show)?;
    let allow_emails = match object.get("allow_emails") {
        Some(v) => patterns(
            v,
            "privacy.allow_emails",
            show,
            PrivacyOptions::parse_email_pattern,
        )?,
        None => Vec::new(),
    };
    let allow_private_ips = match object.get("allow_private_ips") {
        Some(v) => patterns(
            v,
            "privacy.allow_private_ips",
            show,
            PrivacyOptions::parse_ip_rule,
        )?,
        None => Vec::new(),
    };
    let allow_paths = match object.get("allow_paths") {
        Some(v) => globs(v, "privacy.allow_paths", show)?,
        None => Vec::new(),
    };
    Ok(PrivacyConfig {
        allow_emails,
        allow_private_ips,
        allow_paths,
    })
}

#[cfg(test)]
mod tests {
    use super::Config;

    #[test]
    fn applies_defaults() {
        let config = Config::parse(r#"{"types": []}"#).unwrap();
        assert_eq!(
            config.required,
            ["owner", "status", "source", "last_reviewed"]
        );
        assert_eq!(config.exempt_status, ["archived", "superseded"]);
        assert!(config.is_entry_point("README.md"));
        assert!(config.is_entry_point("index.md"));
        assert!(!config.is_entry_point("docs/README.md"));
    }

    #[test]
    fn first_matching_type_wins_and_exclude_comes_first() {
        let config = Config::parse(
            r#"{"types": [
                {"name": "runbook", "include": ["runbooks/**/*.md"], "max_age_days": 90},
                {"name": "doc", "include": ["**/*.md"], "max_age_days": 365}
            ], "exclude": ["drafts/**"]}"#,
        )
        .unwrap();
        assert_eq!(config.type_of("runbooks/a.md"), Some(0));
        assert_eq!(config.type_of("guide.md"), Some(1));
        assert_eq!(config.type_of("drafts/x.md"), None);
        assert_eq!(config.type_of("notes.txt"), None);
    }

    #[test]
    fn rejects_bad_configs() {
        for bad in [
            "",
            "[]",
            "{}",
            r#"{"types": {}}"#,
            r#"{"types": [], "extra": 1}"#,
            r#"{"types": [{"name": "a", "include": ["*.md"]}]}"#,
            r#"{"types": [{"name": "a", "include": ["*.md"], "max_age_days": -1}]}"#,
            r#"{"types": [{"name": "a", "include": ["*.md"], "max_age_days": 1.5}]}"#,
            r#"{"types": [{"name": "a", "include": [], "max_age_days": 1}]}"#,
            r#"{"types": [{"name": "a", "include": ["[x"], "max_age_days": 1}]}"#,
            r#"{"types": [{"name": "a", "include": ["*.md"], "max_age_days": 1},
                          {"name": "a", "include": ["*.md"], "max_age_days": 1}]}"#,
            r#"{"types": [], "required": "owner"}"#,
            r#"{"types": [], "max_file_bytes": 0}"#,
            r#"{"types": [], "privacy": []}"#,
            r#"{"types": [], "privacy": {"extra": []}}"#,
            r#"{"types": [], "privacy": {"allow_emails": ["a/b@example.com"]}}"#,
            r#"{"types": [], "privacy": {"allow_private_ips": ["10.0.0.0/33"]}}"#,
            r#"{"types": [], "privacy": {"allow_paths": ["[bad"]}}"#,
        ] {
            assert!(Config::parse(bad).is_err(), "{bad:?} should be rejected");
        }
    }
}
