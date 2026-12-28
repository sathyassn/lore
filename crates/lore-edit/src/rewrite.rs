//! Writes other targets into the links and labels of one document, and reads
//! the result again before anybody relies on it.

use std::collections::BTreeMap;
use std::ops::Range;

use lore_core::targets::{Kind, Lead, Page, Reference};

use crate::lines::{self, Change};

/// The changes to one document.
#[derive(Default)]
pub(crate) struct Edits {
    /// By the byte at which each begins: the bytes, and what takes their place.
    links: BTreeMap<usize, (Range<usize>, String)>,
    labels: Vec<(String, Change)>,
}

impl Edits {
    /// Notes the new form of `link`. Says whether that is a new change:
    /// several links may use one definition.
    pub fn add(&mut self, link: &Reference, new: &str) -> bool {
        match (&link.bytes, link.kind) {
            (_, Kind::Label(label)) => {
                let change = Change::Exchange(link.target.clone(), new.to_string());
                let change = (label.to_string(), change);
                let is_new = !self.labels.contains(&change);
                self.labels.push(change);
                is_new
            }
            (Some(bytes), _) => {
                let edit = (bytes.clone(), new.to_string());
                self.links.insert(bytes.start, edit).is_none()
            }
            // Without its place there is no new form.
            (None, _) => false,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.links.is_empty() && self.labels.is_empty()
    }

    /// The document `name` with these changes. `leads` gives the line of each
    /// link and where it has to lead then, and `lead` finds where one leads.
    pub fn apply(
        self,
        name: &str,
        content: &str,
        leads: &[(usize, Lead)],
        lead: &dyn Fn(&Reference) -> Lead,
    ) -> Result<String, String> {
        let mut content = content.to_string();
        for (bytes, new) in self.links.into_values().rev() {
            content.replace_range(bytes, &new);
        }
        if !self.labels.is_empty() {
            let edited = lines::change(&content, &self.labels).map_err(|refused| {
                let line = refused
                    .line
                    .map_or(String::new(), |line| format!(":{line}"));
                format!("{name}{line}: {} Nothing written.", refused.message)
            })?;
            content = edited.text;
        }
        // Lore's own result is never written unread.
        let page = Page::read(&content);
        let is_right = |((line, wanted), link): &(&(usize, Lead), &Reference)| {
            *line == link.line && *wanted == lead(link)
        };
        let mut both = leads.iter().zip(&page.references);
        let wrong = both
            .find(|pair| !is_right(pair))
            .map(|((line, _), _)| *line);
        if wrong.is_some() || leads.len() != page.references.len() {
            return Err(format!(
                "Lore's own result did not pass its check ({name}:{}). Nothing written. Please \
                 report this.",
                wrong.unwrap_or(1)
            ));
        }
        Ok(content)
    }
}
