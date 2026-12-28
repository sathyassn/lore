//! Which file of the collection a website address stands for, by the key
//! `addresses` in `lore.yaml`. Nothing here opens a file or the network.

use crate::config::Address;
use crate::links::path_parts;

/// Whether the key `addresses` is read.
pub const BUILT: bool = true;

/// Where an address leads that a setting maps.
pub(crate) enum Mapped<'a> {
    /// It climbs above the top of its site.
    Leaves,
    /// A user name stands in front of this host, so it is not checked. The
    /// report must not show the name.
    WithUser(String),
    To(Place<'a>),
}

/// The places in the collection that an address may stand for.
pub(crate) struct Place<'a> {
    /// The setting that counts.
    pub setting: &'a Address,
    /// Whether other settings fit too, with a shorter beginning.
    pub one_of_several: bool,
    /// The files it may stand for. The first one that exists counts.
    pub files: Vec<String>,
    /// The folder that will do if none of the files exists.
    pub folder: Option<String>,
    /// The place that a report names.
    pub shown: String,
}

/// An address in its parts.
struct Site {
    /// The host in small letters, with its port unless that is the usual one;
    /// empty in an address that begins with `/`.
    host: String,
    /// Whether a user name stands in front of the host.
    has_user: bool,
    /// Decoded, so a part may hold a slash.
    parts: Vec<String>,
    /// Whether it ends in a slash.
    closed: bool,
}

impl Site {
    /// The parts of `address`, or nothing if it begins with neither a slash
    /// nor `http`.
    fn parse(address: &str) -> Option<Site> {
        let address = address.trim();
        // Each beginning with its usual port. One without a scheme counts as
        // `https`.
        let schemes = [("https://", 443), ("http://", 80), ("//", 443)];
        let behind_scheme = schemes.iter().find_map(|(scheme, port)| {
            let start = address.get(..scheme.len())?;
            start
                .eq_ignore_ascii_case(scheme)
                .then(|| (&address[scheme.len()..], *port))
        });
        let (host, path, port) = match behind_scheme {
            Some((rest, port)) => {
                let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
                (&rest[..end], &rest[end..], port)
            }
            None if address.starts_with('/') => ("", address, 0),
            None => return None,
        };
        let (user, host) = match host.rsplit_once('@') {
            Some((user, host)) => (Some(user), host),
            None => (None, host),
        };
        let host = match host.rsplit_once(':') {
            Some((name, "")) => name,
            Some((name, given)) if given.parse() == Ok::<u16, _>(port) => name,
            _ => host,
        };
        let mut parts = path_parts(path);
        let closed = parts.last().is_some_and(String::is_empty);
        parts.retain(|part| !matches!(part.as_str(), "" | "."));
        Some(Site {
            host: host.to_ascii_lowercase(),
            has_user: user.is_some(),
            parts,
            closed,
        })
    }

    /// The beginning in a setting, which may leave out `https://` in front of
    /// a host and the slash in front of a folder.
    fn of_setting(begins: &str) -> Site {
        let first = begins.split('/').next().unwrap_or("");
        let front = match first {
            _ if begins.contains("//") || begins.starts_with('/') => "",
            _ if first.contains(['.', ':']) || first == "localhost" => "//",
            _ => "/",
        };
        Site::parse(&format!("{front}{begins}")).unwrap_or(Site {
            host: String::new(),
            has_user: false,
            parts: Vec::new(),
            closed: false,
        })
    }

    /// Whether this address begins with `beginning`, up to a whole part.
    fn begins_with(&self, beginning: &Site) -> bool {
        self.host == beginning.host && self.parts.starts_with(&beginning.parts)
    }
}

/// Where `target`, the address of a link as written, leads by the `settings`.
/// Nothing if no setting fits. The longest beginning counts.
pub(crate) fn map<'a>(settings: &'a [Address], target: &str) -> Option<Mapped<'a>> {
    if settings.is_empty() {
        return None;
    }
    let mut site = Site::parse(target)?;
    let settings: Vec<(&Address, Site)> = settings
        .iter()
        .map(|setting| (setting, Site::of_setting(&setting.begins)))
        .collect();

    // `..` goes back within the site, as in a browser.
    let mut parts = Vec::new();
    for part in &site.parts {
        if part != ".." {
            parts.push(part.clone());
        } else if parts.pop().is_none() {
            // No beginning can fit such an address, so its site alone counts.
            let fits = settings.iter().any(|(_, begins)| site.host == begins.host);
            return fits.then_some(match site.has_user {
                true => Mapped::WithUser(site.host),
                false => Mapped::Leaves,
            });
        }
    }
    site.parts = parts;

    let fitting = settings
        .iter()
        .filter(|(_, begins)| site.begins_with(begins));
    let one_of_several = fitting.clone().count() > 1;
    let (setting, begins) = fitting.max_by_key(|(_, begins)| begins.parts.len())?;
    if site.has_user {
        return Some(Mapped::WithUser(site.host));
    }
    let rest = &site.parts[begins.parts.len()..];
    // No name of a file holds a slash. The report shows it as the link does.
    let with_slash = rest.iter().any(|part| part.contains('/'));
    let rest: Vec<String> = rest.iter().map(|part| part.replace('/', "%2F")).collect();
    let rest = file_name_of(&rest.join("/"), setting);
    // Replaced signs may have become a part that leads to another folder.
    let elsewhere = rest
        .split('/')
        .any(|part| matches!(part, "." | "..") || part.is_empty() && !rest.is_empty());
    let base = join(&setting.folder, &rest);

    let mut files = Vec::new();
    let mut folder = None;
    let as_file = !rest.is_empty() && !site.closed;
    let page = match &setting.index {
        Some(index) => {
            let page = join(&base, index);
            files.push(page.clone());
            page
        }
        None if rest.is_empty() => base.clone(),
        None => format!("{base}.md"),
    };
    if as_file {
        files.push(base.clone());
    }
    if setting.index.is_none() {
        if !rest.is_empty() {
            files.push(page.clone());
        }
        folder = Some(base.clone());
    }
    let shown = if as_file && has_ending(&rest) {
        base
    } else {
        page
    };
    if with_slash || elsewhere {
        files.clear();
        folder = None;
    }
    Some(Mapped::To(Place {
        setting,
        one_of_several,
        files,
        folder,
        shown,
    }))
}

/// What is wrong with a `setting` whose places could lie outside its folder, or
/// whose beginning the report must not show.
pub(crate) fn fault_of(setting: &Address) -> Option<&'static str> {
    let leads_on = |name: &str| name.contains(['/', '\\']) || matches!(name.trim(), "." | "..");
    let signs = setting.replace.iter();
    let mut instead = signs.map(|(_, instead)| instead.as_str());
    if instead.any(|instead| instead.contains(['/', '\\']) || instead == "..") {
        return Some(
            "replace must not write a slash or \"..\", so that every file stays in the folder of \
             the entry. Choose another sign.",
        );
    }
    if setting.index.as_deref().is_some_and(leads_on) {
        return Some(
            "index needs the name of a file in the folder of the entry, for example index.md.",
        );
    }
    Site::of_setting(&setting.begins)
        .has_user
        .then_some("begins must not hold a user name in front of the host. Remove it.")
}

/// Whether a setting begins with the folder `first` of an address that begins
/// with a slash. Then the settings leave out its other pages on purpose.
pub(crate) fn is_partly_set(settings: &[Address], first: &str) -> bool {
    settings.iter().any(|setting| {
        let begins = Site::of_setting(&setting.begins);
        begins.host.is_empty() && begins.parts.first().is_some_and(|part| part == first)
    })
}

/// The setting for the site whose folder holds the file at `path`; of several
/// the one with the longest folder. Only settings with a rule for headings.
pub(crate) fn heading_rule<'a>(settings: &'a [Address], path: &str) -> Option<&'a Address> {
    settings
        .iter()
        .filter(|setting| setting.heading_space.is_some())
        .filter(|setting| {
            path.strip_prefix(&setting.folder)
                .is_some_and(|rest| rest.starts_with('/'))
        })
        .max_by_key(|setting| setting.folder.len())
}

/// The part `rest` of an address as the names of files write it.
fn file_name_of(rest: &str, setting: &Address) -> String {
    let mut out = String::with_capacity(rest.len());
    let mut left = rest;
    while let Some(c) = left.chars().next() {
        let signs = setting.replace.iter();
        let longest = signs
            .filter(|(sign, _)| !sign.is_empty() && left.starts_with(sign.as_str()))
            .max_by_key(|(sign, _)| sign.len());
        if let Some((sign, instead)) = longest {
            out.push_str(instead);
            left = &left[sign.len()..];
            continue;
        }
        if setting.lower_case {
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
        left = &left[c.len_utf8()..];
    }
    out
}

fn join(folder: &str, name: &str) -> String {
    if name.is_empty() {
        folder.to_string()
    } else {
        format!("{folder}/{name}")
    }
}

/// Whether the last part of `path` ends like a file, as `dial.png` does and
/// `release-1.2` does not.
fn has_ending(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name.rsplit_once('.').is_some_and(|(before, ending)| {
        !before.is_empty()
            && (2..=8).contains(&ending.len())
            && ending.starts_with(|c: char| c.is_ascii_alphabetic())
            && ending.chars().all(|c| c.is_ascii_alphanumeric())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setting(begins: &str, folder: &str) -> Address {
        Address {
            begins: begins.to_string(),
            folder: folder.to_string(),
            lower_case: true,
            index: Some("index.md".to_string()),
            replace: vec![(":".to_string(), "_colon_".to_string())],
            heading_space: None,
        }
    }

    /// The place that a report names, `leaves`, or `-` if no setting fits.
    fn place(settings: &[Address], target: &str) -> String {
        match map(settings, target) {
            Some(Mapped::To(place)) => place.shown,
            Some(Mapped::Leaves) => "leaves".to_string(),
            Some(Mapped::WithUser(host)) => format!("user at {host}"),
            None => "-".to_string(),
        }
    }

    #[test]
    fn check_13_to_17_an_address_that_begins_with_a_slash() {
        let settings = [setting("/docs", "web"), setting("/docs/css", "web/css")];
        for (target, expected) in [
            ("/docs/css/Color", "web/css/color/index.md"),
            ("/docs/css/Color/", "web/css/color/index.md"),
            ("/docs/css/Color?from=menu#syntax", "web/css/color/index.md"),
            ("/docs/css/Co%6Cor", "web/css/color/index.md"),
            ("/docs/css/:hover", "web/css/_colon_hover/index.md"),
            ("/docs/css", "web/css/index.md"),
            ("/docs/css/dial.png", "web/css/dial.png"),
            ("/docs/css/Release-1.2", "web/css/release-1.2/index.md"),
            ("/docs/cssom/View", "web/cssom/view/index.md"),
            ("/docs/css/../html/A", "web/html/a/index.md"),
            ("/docs/css/../../../private.md", "leaves"),
            ("/docs/css/%2e%2e/../../private.md", "leaves"),
            ("/docs/../private.md", "-"),
            ("/docsify/a", "-"),
            ("docs/css/Color", "-"),
            ("#syntax", "-"),
        ] {
            assert_eq!(place(&settings, target), expected, "{target}");
        }
        assert_eq!(place(&settings[1..], "/docs/cssom/View"), "-");
    }

    #[test]
    fn check_18_a_full_web_address() {
        for begins in ["docs.example.org/css", "https://docs.example.org/css"] {
            let settings = [setting(begins, "web/css")];
            for target in [
                "https://docs.example.org/css/Color",
                "HTTP://Docs.Example.org/css/Color#syntax",
                "//docs.example.org/css/Color",
            ] {
                assert_eq!(place(&settings, target), "web/css/color/index.md");
            }
            for target in [
                "https://example.org/css/Color",
                "https://docs.example.org",
                "https://docs.example.org.example.com/css/Color",
                "docs.example.org/css/Color",
                "/css/Color",
                "mailto:css@docs.example.org",
            ] {
                assert_eq!(place(&settings, target), "-", "{target}");
            }
        }
    }

    #[test]
    fn a_setting_without_index_means_the_page_or_the_folder() {
        let plain = Address {
            lower_case: false,
            index: None,
            replace: Vec::new(),
            ..setting("docs", "guides")
        };
        let settings = [plain];
        let Some(Mapped::To(place)) = map(&settings, "/docs/Setup") else {
            panic!("the setting fits");
        };
        assert_eq!(place.files, ["guides/Setup", "guides/Setup.md"]);
        assert_eq!(place.folder.as_deref(), Some("guides/Setup"));
        assert_eq!(place.shown, "guides/Setup.md");
    }

    #[test]
    fn signs_are_replaced_once_and_the_longest_first() {
        let mut rule = setting("/a", "a");
        rule.replace = vec![
            (":".to_string(), "-".to_string()),
            ("::".to_string(), "_Two:_".to_string()),
            ("-".to_string(), "+".to_string()),
            (String::new(), "never".to_string()),
        ];
        assert_eq!(file_name_of("A::b:c-D", &rule), "a_Two:_b-c+d");
    }
}
