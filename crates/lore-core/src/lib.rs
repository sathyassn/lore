//! lore-core: reads a collection of Markdown documents, checks it and answers
//! questions about it.
//!
//! [`check`] reads every document that the settings in [`Config`] do not
//! exclude, and returns a [`Report`] of what is wrong with the labels, their
//! dates, the names of files, the links, the orphans, the style and private
//! data.
//! [`index::build`] uses the same checks to make a Markdown index and a
//! `lore-manifest/v2` manifest, always with the same bytes. [`find`] and
//! [`due`] answer questions about the documents that [`documents::read`]
//! returns. [`privacy::scan`] searches for private data and returns a
//! `lore-privacy/v2` [`PrivacyReport`] that holds none of the values. Nothing
//! in `lore-core` writes a file, opens a network connection or runs another
//! program.

pub mod addresses;
pub mod adoption;
pub mod config;
pub mod date;
pub mod documents;
pub mod due;
pub mod files;
pub mod find;
pub mod folder;
pub mod frontmatter;
pub mod glob;
pub mod index;
pub mod labels;
pub mod layers;
pub mod links;
pub mod markdown;
pub mod privacy;
pub mod proposal;
pub mod report;
pub mod style;
pub mod targets;
pub mod unfinished;
pub mod walk;
pub mod words;

use std::fmt;
use std::fs;
use std::path::Path;

pub use config::{Config, ConfigError, PrivacyConfig, CONFIG_FILE};
pub use date::Date;
pub use documents::check;
pub use index::{
    ArtifactKind, DriftItem, DriftReport, DriftStatus, Index, IndexDoc, IndexOutcome,
    MANIFEST_SCHEMA,
};
pub use privacy::{
    IpAllowRule, PrivacyCategory, PrivacyFinding, PrivacyOptions, PrivacyReport, PRIVACY_SCHEMA,
};
pub use report::{Check, Fact, Finding, Paths, Report, TreePath, SCHEMA};

use glob::Show;

/// Input the check cannot run on: a missing tree or an unusable config.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputError(pub String);

impl fmt::Display for InputError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for InputError {}

/// Reads and validates a config file.
pub fn load_config(path: &Path) -> Result<Config, InputError> {
    load_config_as(
        path,
        &privacy::show_native_path(Paths::Revealed, path),
        &str::to_string,
    )
}

/// [`load_config`], with errors that call the file `shown` and give the
/// values written in it as `show` does.
pub fn load_config_as(path: &Path, shown: &str, show: Show) -> Result<Config, InputError> {
    Config::load(path, shown, show)
}

/// Whether something other than a regular file is at `path`, behind links too.
/// Reading a named pipe would wait for a writer, and a device may never end.
pub(crate) fn is_special(path: &Path) -> bool {
    fs::metadata(path).is_ok_and(|meta| !meta.is_file())
}
